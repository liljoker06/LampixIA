"""Asset checks. The blocking ones stop the run before the manifest is written.

In CI a failed check fails the job, so nothing reaches GitHub Pages: the app keeps
the previous feed rather than getting a broken one.
"""

import json
from datetime import date
from typing import Any

from dagster import AssetCheckResult, AssetCheckSeverity, MetadataValue, asset_check

from .assets.catalog import model_catalog
from .assets.feed import data_feed_manifest, versions_file
from .assets.versions import software_versions
from .lib.catalog import is_gated
from .lib.contract import catalog_problems, manifest_problems, versions_problems
from .resources import CuratedLists, DataFeed


def _failed(problems: list[str]) -> dict[str, Any]:
    return {"problems": MetadataValue.json(problems[:20]), "count": len(problems)}


@asset_check(asset=software_versions, blocking=True, description="Enough products: a short list means a broken source.")
def enough_products(software_versions: dict[str, Any], lists: CuratedLists) -> AssetCheckResult:
    floor = lists.versions().checks.min_products
    count = len(software_versions["products"])
    return AssetCheckResult(passed=count >= floor, metadata={"products": count, "floor": floor})


@asset_check(
    asset=software_versions,
    blocking=True,
    description="The newest release cycles of key products are there (Python, Node.js, Rust…): the source is current.",
)
def latest_cycles_present(
    software_versions: dict[str, Any], lists: CuratedLists, feed: DataFeed
) -> AssetCheckResult:
    today = feed.clock().date()
    by_id = {p["id"]: p for p in software_versions["products"]}
    report: dict[str, Any] = {}
    stale: list[str] = []
    for product, max_age in lists.versions().checks.fresh_cycles.items():
        releases = (by_id.get(product) or {}).get("releases") or []
        newest = releases[0] if releases else None
        if newest is None or not newest["releaseDate"]:
            stale.append(f"{product}: missing")
            continue
        age = (today - date.fromisoformat(newest["releaseDate"])).days
        report[product] = {"cycle": newest["cycle"], "released": newest["releaseDate"], "latest": newest["latest"]}
        if age > max_age:
            stale.append(f"{product} {newest['cycle']}: {age} days old, over {max_age}")
    return AssetCheckResult(
        passed=not stale, metadata={"newest cycles": MetadataValue.json(report), "stale": MetadataValue.json(stale)}
    )


@asset_check(
    asset=software_versions,
    blocking=True,
    description="Every field has the contract's type: ISO dates, yes/no flags, lowercase aliases, newest first.",
)
def versions_follow_contract(software_versions: dict[str, Any]) -> AssetCheckResult:
    doc = {"schema": 1, "generatedAt": "2000-01-01T00:00:00Z", "products": software_versions["products"]}
    problems = versions_problems(doc)
    return AssetCheckResult(passed=not problems, metadata=_failed(problems))


@asset_check(asset=versions_file, blocking=True, description="The file on disk was built today and carries today's version.")
def versions_built_today(versions_file: dict[str, Any], feed: DataFeed) -> AssetCheckResult:
    today = feed.clock().date().isoformat()
    path = feed.data_dir / versions_file["path"]
    doc = json.loads(path.read_text(encoding="utf-8"))
    problems = []
    if not str(doc.get("generatedAt", "")).startswith(today):
        problems.append(f"generatedAt {doc.get('generatedAt')}, not today ({today})")
    if not versions_file["path"].startswith(f"versions-{today}"):
        problems.append(f"{versions_file['path']} does not carry today's date")
    return AssetCheckResult(passed=not problems, metadata=_failed(problems))


@asset_check(
    asset=model_catalog,
    blocking=True,
    description=(
        "Every model has a variant, every file a size, variants smallest first, and most "
        "GGUF headers were read (blockCount known)."
    ),
)
def catalog_sanity(model_catalog: dict[str, Any], lists: CuratedLists) -> AssetCheckResult:
    checks = lists.catalog().checks
    models = model_catalog["models"]
    doc = {"schema": 1, "generatedAt": "2000-01-01T00:00:00Z", "models": models}
    problems = catalog_problems(doc)
    readable = [m for m in models if not is_gated({"gated": m["summary"]["gated"]})]
    with_shape = [m for m in readable if (m["meta"] or {}).get("blockCount")]
    ratio = len(with_shape) / len(readable) if readable else 0.0
    if ratio < checks.min_meta_ratio:
        problems.append(f"GGUF header read for {len(with_shape)}/{len(readable)} models, under {checks.min_meta_ratio:.0%}")
    return AssetCheckResult(
        passed=not problems,
        metadata={
            **_failed(problems),
            "models": len(models),
            "headers read": f"{len(with_shape)}/{len(readable)}",
            "without header": MetadataValue.json([m["id"] for m in readable if m not in with_shape]),
        },
    )


@asset_check(
    asset=model_catalog,
    blocking=True,
    description="Most curated repositories still exist: many missing ones mean catalog.yml needs a review.",
)
def curated_models_resolved(model_catalog: dict[str, Any], lists: CuratedLists) -> AssetCheckResult:
    floor = lists.catalog().checks.min_curated_ratio
    listed, resolved = model_catalog["curatedListed"], model_catalog["curatedResolved"]
    ratio = resolved / listed if listed else 0.0
    severity = AssetCheckSeverity.ERROR if ratio < floor else AssetCheckSeverity.WARN
    return AssetCheckResult(
        passed=resolved == listed,
        severity=severity,
        metadata={"resolved": f"{resolved}/{listed}", "floor": f"{floor:.0%}"},
    )


@asset_check(
    asset=data_feed_manifest,
    blocking=True,
    description="The manifest names existing files whose size and SHA-256 match, under the size limit, valid by the contract.",
)
def manifest_matches_files(data_feed_manifest: dict[str, Any], feed: DataFeed, lists: CuratedLists) -> AssetCheckResult:
    max_bytes = int(lists.catalog().checks.max_file_mb * 1_000_000)
    problems = manifest_problems(feed.data_dir, max_file_bytes=max_bytes)
    today = feed.clock().date().isoformat()
    if data_feed_manifest["version"].split(".", 1)[0] != today:
        problems.append(f"version {data_feed_manifest['version']} is not today's ({today})")
    return AssetCheckResult(passed=not problems, metadata=_failed(problems))


ALL_CHECKS = [
    enough_products,
    latest_cycles_present,
    versions_follow_contract,
    versions_built_today,
    catalog_sanity,
    curated_models_resolved,
    manifest_matches_files,
]
