"""Dagster resources: polite HTTP, the Hugging Face Hub, the curated lists and the feed folder."""

from __future__ import annotations

import hashlib
import json
import os
import time
from dataclasses import dataclass, field
from datetime import UTC, datetime
from pathlib import Path
from typing import Any
from urllib.parse import quote, urlencode

import requests
from dagster import ConfigurableResource, InitResourceContext, get_dagster_logger
from pydantic import PrivateAttr

from .config import CatalogConfig, VersionsConfig, load_catalog_config, load_versions_config

USER_AGENT = "Djinio-mlops (+https://github.com/liljoker06/LampixIA)"


@dataclass(frozen=True)
class HttpResponse:
    url: str
    status: int
    content: bytes
    headers: dict[str, str] = field(default_factory=dict)  # lower-case names
    from_cache: bool = False

    def json(self) -> Any:
        return json.loads(self.content)


class HttpError(RuntimeError):
    def __init__(self, url: str, status: int, detail: str = "") -> None:
        super().__init__(f"HTTP {status} for {url}" + (f": {detail}" if detail else ""))
        self.url = url
        self.status = status


class HttpClient(ConfigurableResource):
    """HTTP GET with an honest User-Agent, timeouts, retries and an optional disk cache.

    The cache is for development: it keeps a few hours of responses so that a rebuild
    does not ask the sources again. CI runs without it. Request headers (a token, for
    instance) are never written to the cache.
    """

    user_agent: str = USER_AGENT
    timeout_s: float = 30.0
    retries: int = 3
    cache_dir: str | None = None
    cache_ttl_hours: float = 20.0

    _session: requests.Session | None = PrivateAttr(default=None)

    def setup_for_execution(self, context: InitResourceContext) -> None:
        self._session = self._new_session()

    def teardown_after_execution(self, context: InitResourceContext) -> None:
        if self._session is not None:
            self._session.close()
            self._session = None

    def _new_session(self) -> requests.Session:
        session = requests.Session()
        session.headers["User-Agent"] = self.user_agent
        return session

    @property
    def session(self) -> requests.Session:
        if self._session is None:
            self._session = self._new_session()
        return self._session

    # -- public API ---------------------------------------------------------------

    def get(
        self,
        url: str,
        *,
        params: dict[str, Any] | list[tuple[str, Any]] | None = None,
        headers: dict[str, str] | None = None,
        max_bytes: int | None = None,
        use_cache: bool = True,
        allow: tuple[int, ...] = (),
    ) -> HttpResponse:
        """GETs `url`. Statuses other than 2xx raise `HttpError`, unless listed in `allow`."""
        full = f"{url}?{urlencode(params, doseq=True)}" if params else url
        cache_key = self._cache_key(full, headers)
        if use_cache and (cached := self._cache_read(cache_key)) is not None:
            return cached
        response = self._send(full, headers or {}, max_bytes)
        if not (200 <= response.status < 300) and response.status not in allow:
            raise HttpError(full, response.status, response.content[:200].decode("utf-8", "replace"))
        if use_cache and 200 <= response.status < 300:
            self._cache_write(cache_key, response)
        return response

    def get_json(self, url: str, **kwargs: Any) -> Any:
        return self.get(url, **kwargs).json()

    # -- network ------------------------------------------------------------------

    def _send(self, url: str, headers: dict[str, str], max_bytes: int | None) -> HttpResponse:
        log = get_dagster_logger()
        delay = 2.0
        for attempt in range(self.retries + 1):
            try:
                with self.session.get(url, headers=headers, timeout=self.timeout_s, stream=True) as r:
                    content = _read(r, max_bytes)
                    response = HttpResponse(
                        url=r.url,
                        status=r.status_code,
                        content=content,
                        headers={k.lower(): v for k, v in r.headers.items()},
                    )
            except (requests.ConnectionError, requests.Timeout) as err:
                if attempt == self.retries:
                    raise
                log.warning(f"{url}: {err.__class__.__name__}, retrying in {delay:.0f}s")
                time.sleep(delay)
                delay *= 2
                continue
            if response.status in (429, 500, 502, 503, 504) and attempt < self.retries:
                wait = _retry_after(response.headers.get("retry-after"), delay)
                log.warning(f"{url}: HTTP {response.status}, retrying in {wait:.0f}s")
                time.sleep(wait)
                delay *= 2
                continue
            return response
        raise AssertionError("unreachable")

    # -- cache --------------------------------------------------------------------

    def _cache_key(self, url: str, headers: dict[str, str] | None) -> str:
        # The range changes the body; credentials do not (public data only).
        rng = (headers or {}).get("Range", "")
        return hashlib.sha256(f"{url}\n{rng}".encode()).hexdigest()

    def _cache_paths(self, key: str) -> tuple[Path, Path] | None:
        if not self.cache_dir:
            return None
        base = Path(self.cache_dir) / key[:2]
        return base / f"{key}.json", base / f"{key}.body"

    def _cache_read(self, key: str) -> HttpResponse | None:
        paths = self._cache_paths(key)
        if paths is None or not paths[0].exists() or not paths[1].exists():
            return None
        meta = json.loads(paths[0].read_text(encoding="utf-8"))
        if time.time() - meta["stored_at"] > self.cache_ttl_hours * 3600:
            return None
        return HttpResponse(meta["url"], meta["status"], paths[1].read_bytes(), meta["headers"], from_cache=True)

    def _cache_write(self, key: str, response: HttpResponse) -> None:
        paths = self._cache_paths(key)
        if paths is None:
            return
        paths[0].parent.mkdir(parents=True, exist_ok=True)
        paths[1].write_bytes(response.content)
        meta = {"url": response.url, "status": response.status, "headers": response.headers, "stored_at": time.time()}
        paths[0].write_text(json.dumps(meta), encoding="utf-8")


def _read(response: requests.Response, max_bytes: int | None) -> bytes:
    if max_bytes is None:
        return response.content
    # A server that ignores the range sends the whole file: stop reading early.
    out = bytearray()
    for chunk in response.iter_content(chunk_size=64 * 1024):
        out += chunk
        if len(out) >= max_bytes:
            break
    return bytes(out[:max_bytes])


def _retry_after(value: str | None, default: float) -> float:
    try:
        return min(max(float(value), 1.0), 60.0) if value else default
    except ValueError:
        return default


class HuggingFaceHub(ConfigurableResource):
    """Read-only access to the Hugging Face Hub API.

    A token is optional: when the variable named by `token_env` is set, it opens the
    GGUF headers of gated repositories. It is read at run time (never stored in the
    resource's config, so the UI never shows it) and sent to huggingface.co only.
    """

    http: HttpClient
    base_url: str = "https://huggingface.co"
    token_env: str = "HF_TOKEN"
    header_bytes: int = 512 * 1024

    def _token_headers(self) -> dict[str, str]:
        token = os.environ.get(self.token_env, "").strip() if self.token_env else ""
        return {"Authorization": f"Bearer {token}"} if token else {}

    @property
    def has_token(self) -> bool:
        return bool(self._token_headers())

    def list_gguf_models(self, *, sort: str, limit: int) -> list[dict[str, Any]]:
        params = [("filter", "gguf"), ("sort", sort), ("direction", "-1"), ("limit", str(limit))]
        params += [
            ("expand[]", e)
            for e in ("downloads", "likes", "lastModified", "createdAt", "cardData", "pipeline_tag", "gated")
        ]
        return self.http.get_json(f"{self.base_url}/api/models", params=params)

    def model(self, repo: str) -> dict[str, Any]:
        """A repository with its files (sizes, SHA-256) and GGUF summary (`chat_template`…)."""
        params = [("blobs", "true")] + [
            ("expand[]", e)
            for e in (
                "siblings",
                "gguf",
                "downloads",
                "likes",
                "lastModified",
                "createdAt",
                "cardData",
                "pipeline_tag",
                "gated",
            )
        ]
        return self.http.get_json(f"{self.base_url}/api/models/{quote(repo, safe='/')}", params=params)

    def file_url(self, repo: str, path: str) -> str:
        return f"{self.base_url}/{quote(repo, safe='/')}/resolve/main/{quote(path, safe='/')}"

    def read_header(self, repo: str, path: str) -> bytes:
        """The first `header_bytes` of a file, with a range request."""
        headers = {"Range": f"bytes=0-{self.header_bytes - 1}", **self._token_headers()}
        response = self.http.get(self.file_url(repo, path), headers=headers, max_bytes=self.header_bytes)
        return response.content


class CuratedLists(ConfigurableResource):
    """The reviewed inputs of the feed: `versions.yml` and `catalog.yml`."""

    versions_path: str
    catalog_path: str

    def versions(self) -> VersionsConfig:
        return load_versions_config(Path(self.versions_path))

    def catalog(self) -> CatalogConfig:
        return load_catalog_config(Path(self.catalog_path))


class DataFeed(ConfigurableResource):
    """Where the feed is assembled, and where it is published.

    `out_dir` becomes the GitHub Pages site: `index.html` and `data/v1/`.
    """

    out_dir: str
    base_url: str = "https://liljoker06.github.io/LampixIA/"
    version: str = ""  # empty: the UTC date of the build (`.2`, `.3`… for a second build that day)
    now: str = ""  # empty: the real clock; an ISO timestamp pins it (tests)
    keep_previous: bool = True  # also serve the previous version's files for a day

    @property
    def site_dir(self) -> Path:
        return Path(self.out_dir)

    @property
    def data_dir(self) -> Path:
        return self.site_dir / "data" / "v1"

    @property
    def data_url(self) -> str:
        return self.base_url.rstrip("/") + "/data/v1/"

    def clock(self) -> datetime:
        if self.now:
            return datetime.fromisoformat(self.now.replace("Z", "+00:00")).astimezone(UTC)
        return datetime.now(UTC)
