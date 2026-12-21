"""Assembles the published feed: versioned files, the index page, the manifest last."""

import json
import re
from datetime import timedelta
from pathlib import Path
from typing import Any

import requests
from dagster import AssetExecutionContext, FreshnessPolicy, MetadataValue, asset

from ..lib import site
from ..lib.contract import SCHEMA, sha256_file
from ..resources import DataFeed, HttpClient, HttpError

_SAFE_NAME = re.compile(r"^[a-z]+-\d{4}-\d{2}-\d{2}(\.\d+)?\.json$")


def next_version(today: str, published: str | None) -> str:
    """The UTC date; `.2`, `.3`… when the published feed already carries today's date."""
    if not published or published.split(".", 1)[0] != today:
        return today
    _, _, n = published.partition(".")
    return f"{today}.{int(n or 1) + 1}"


def _write_json(path: Path, doc: Any, *, pretty: bool = False) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    text = json.dumps(doc, ensure_ascii=False, indent=2) if pretty else json.dumps(doc, ensure_ascii=False, separators=(",", ":"))
    path.write_text(text + "\n", encoding="utf-8", newline="\n")


def _file_ref(path: Path, **extra: Any) -> dict[str, Any]:
    return {"path": path.name, "sha256": sha256_file(path), "size": path.stat().st_size, **extra}


@asset(
    group_name="feed",
    kinds={"python"},
    description=(
        "This build's version and time. The version is the UTC date, with `.2`, `.3`… "
        "when the feed already published today carries that date."
    ),
)
def build_info(context: AssetExecutionContext, feed: DataFeed, http: HttpClient) -> dict[str, Any]:
    now = feed.clock()
    previous: dict[str, Any] | None = None
    try:
        response = http.get(feed.data_url + "manifest.json", use_cache=False, allow=(404,))
        if response.status == 200:
            previous = response.json()
    except (HttpError, requests.RequestException, ValueError) as err:
        context.log.warning(f"could not read the published manifest: {err}")
    published = previous.get("version") if isinstance(previous, dict) else None
    version = feed.version or next_version(now.date().isoformat(), published)
    context.add_output_metadata({"version": version, "published version": published or "none"})
    return {"version": version, "generatedAt": now.strftime("%Y-%m-%dT%H:%M:%SZ"), "previous": previous}


@asset(group_name="feed", kinds={"json"}, description="data/v1/versions-<version>.json")
def versions_file(
    context: AssetExecutionContext, feed: DataFeed, build_info: dict[str, Any], software_versions: dict[str, Any]
) -> dict[str, Any]:
    path = feed.data_dir / f"versions-{build_info['version']}.json"
    doc = {"schema": SCHEMA, "generatedAt": build_info["generatedAt"], "products": software_versions["products"]}
    _write_json(path, doc)
    ref = _file_ref(path, source=software_versions["source"])
    context.add_output_metadata({"path": MetadataValue.path(str(path)), "bytes": ref["size"], "sha256": ref["sha256"]})
    return ref


@asset(group_name="feed", kinds={"json"}, description="data/v1/catalog-<version>.json")
def catalog_file(
    context: AssetExecutionContext, feed: DataFeed, build_info: dict[str, Any], model_catalog: dict[str, Any]
) -> dict[str, Any]:
    path = feed.data_dir / f"catalog-{build_info['version']}.json"
    doc = {"schema": SCHEMA, "generatedAt": build_info["generatedAt"], "models": model_catalog["models"]}
    _write_json(path, doc)
    ref = _file_ref(path, source=model_catalog["source"])
    context.add_output_metadata({"path": MetadataValue.path(str(path)), "bytes": ref["size"], "sha256": ref["sha256"]})
    return ref


@asset(
    group_name="feed",
    kinds={"json"},
    description=(
        "The previous version's files, copied from the live site and checked against its "
        "manifest: an app that read the old manifest just before a deploy can still fetch them."
    ),
)
def previous_feed_files(
    context: AssetExecutionContext, feed: DataFeed, http: HttpClient, build_info: dict[str, Any]
) -> dict[str, Any]:
    previous = build_info.get("previous")
    if not feed.keep_previous or not isinstance(previous, dict) or previous.get("version") == build_info["version"]:
        return {"version": None, "files": []}
    kept: list[str] = []
    for name, entry in (previous.get("files") or {}).items():
        rel = str(entry.get("path", ""))
        if not _SAFE_NAME.match(rel):
            context.log.warning(f"previous {name}: unexpected path {rel!r}, skipped")
            continue
        try:
            content = http.get(feed.data_url + rel, use_cache=False).content
        except (HttpError, requests.RequestException) as err:
            context.log.warning(f"previous {name}: {err}")
            continue
        target = feed.data_dir / rel
        target.parent.mkdir(parents=True, exist_ok=True)
        target.write_bytes(content)
        if sha256_file(target) != entry.get("sha256") or target.stat().st_size != entry.get("size"):
            target.unlink()
            context.log.warning(f"previous {name}: {rel} does not match its manifest, skipped")
            continue
        kept.append(rel)
    context.add_output_metadata({"previous version": previous.get("version"), "files": MetadataValue.json(kept)})
    return {"version": previous.get("version"), "files": kept}


@asset(group_name="feed", kinds={"html"}, description="index.html: what the feed is, what it holds, its sources.")
def site_index(
    context: AssetExecutionContext,
    feed: DataFeed,
    build_info: dict[str, Any],
    versions_file: dict[str, Any],
    catalog_file: dict[str, Any],
) -> dict[str, Any]:
    path = feed.site_dir / "index.html"
    path.parent.mkdir(parents=True, exist_ok=True)
    html = site.index_html(
        version=build_info["version"],
        generated_at=build_info["generatedAt"],
        files={"versions": versions_file, "catalog": catalog_file},
        sources=[versions_file["source"], catalog_file["source"]],
    )
    path.write_text(html, encoding="utf-8", newline="\n")
    context.add_output_metadata({"path": MetadataValue.path(str(path))})
    return {"path": "index.html", "size": path.stat().st_size}


@asset(
    group_name="feed",
    kinds={"json"},
    description=(
        "data/v1/manifest.json, written last: it only names files that exist and passed "
        "their checks. Files of older builds are removed from the site."
    ),
    freshness_policy=FreshnessPolicy.time_window(fail_window=timedelta(hours=30), warn_window=timedelta(hours=26)),
)
def data_feed_manifest(
    context: AssetExecutionContext,
    feed: DataFeed,
    build_info: dict[str, Any],
    versions_file: dict[str, Any],
    catalog_file: dict[str, Any],
    site_index: dict[str, Any],
    previous_feed_files: dict[str, Any],
) -> dict[str, Any]:
    files = {
        name: {k: ref[k] for k in ("path", "sha256", "size")}
        for name, ref in (("versions", versions_file), ("catalog", catalog_file))
    }
    manifest = {
        "schema": SCHEMA,
        "version": build_info["version"],
        "generatedAt": build_info["generatedAt"],
        "files": files,
        "sources": [versions_file["source"], catalog_file["source"]],
    }
    _write_json(feed.data_dir / "manifest.json", manifest, pretty=True)

    keep = {"manifest.json", *(f["path"] for f in files.values()), *previous_feed_files["files"]}
    removed = []
    for stray in sorted(feed.data_dir.iterdir()):
        if stray.is_file() and stray.name not in keep:
            stray.unlink()
            removed.append(stray.name)
    context.add_output_metadata(
        {
            "version": manifest["version"],
            "manifest": MetadataValue.json(manifest),
            "removed from the site": MetadataValue.json(removed),
        }
    )
    return manifest
