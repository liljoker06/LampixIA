"""Offline tests: the network is cut, and recorded answers stand in for the sources."""

from __future__ import annotations

import json
from pathlib import Path
from urllib.parse import unquote, urlsplit

import pytest
import requests

from lampix_mlops.resources import HttpClient, HttpResponse

FIXTURES = Path(__file__).parent / "fixtures"
SITE = "https://liljoker06.github.io/LampixIA/"


@pytest.fixture(autouse=True)
def no_network(monkeypatch: pytest.MonkeyPatch) -> None:
    def refuse(*args: object, **kwargs: object) -> None:
        raise AssertionError("tests run offline: a request reached the network")

    monkeypatch.setattr(requests.Session, "send", refuse)


class ReplayHttp(HttpClient):
    """Answers from `tests/fixtures/` instead of the network.

    `live_site` (optional) stands for the published GitHub Pages site: a folder from
    an earlier build. Without it the site answers 404, as before the first deploy.
    """

    fixtures_dir: str = str(FIXTURES)
    live_site: str | None = None

    def _send(self, url: str, headers: dict[str, str], max_bytes: int | None) -> HttpResponse:
        parts = urlsplit(url)
        root = Path(self.fixtures_dir)
        path = unquote(parts.path)
        file: Path | None = None
        if parts.netloc == "endoflife.date":
            file = root / "endoflife_products_full.json"
        elif parts.netloc == "huggingface.co" and path == "/api/models":
            file = root / "hf" / "trending.json"
        elif parts.netloc == "huggingface.co" and path.startswith("/api/models/"):
            file = root / "hf" / (path.removeprefix("/api/models/").replace("/", "__") + ".json")
        elif parts.netloc == "huggingface.co" and "/resolve/main/" in path:
            repo, _, rel = path.lstrip("/").partition("/resolve/main/")
            file = root / "gguf" / f"{repo.replace('/', '__')}__{rel.replace('/', '__')}.head"
        elif url.startswith(SITE) and self.live_site:
            file = Path(self.live_site) / path.removeprefix(urlsplit(SITE).path)
        if file is None or not file.exists():
            return HttpResponse(url=url, status=404, content=b"not found")
        content = file.read_bytes()
        return HttpResponse(url=url, status=200, content=content[:max_bytes] if max_bytes else content)


@pytest.fixture
def replay() -> ReplayHttp:
    return ReplayHttp()


def load(name: str) -> object:
    return json.loads((FIXTURES / name).read_text(encoding="utf-8"))
