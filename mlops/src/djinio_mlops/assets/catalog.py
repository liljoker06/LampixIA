"""The curated model catalog, from the Hugging Face Hub."""

from datetime import UTC, datetime
from typing import Any

from dagster import AssetExecutionContext, MetadataValue, asset

from ..lib import catalog as cat
from ..lib.gguf import GgufError, parse_metadata
from ..lib.variants import group_variants, is_drafter_meta
from ..resources import CuratedLists, HttpError, HuggingFaceHub

HUGGINGFACE = {
    "id": "huggingface",
    "name": "Hugging Face Hub",
    "url": "https://huggingface.co",
    "license": "Each model's own license, given in its catalog entry",
}


def _now() -> str:
    return datetime.now(UTC).strftime("%Y-%m-%dT%H:%M:%SZ")


@asset(
    group_name="sources",
    kinds={"api"},
    description=(
        "Hugging Face API answers for the curated repositories of catalog.yml, plus the "
        "trending GGUF repositories picked by its discovery rules."
    ),
)
def hf_model_repos(context: AssetExecutionContext, hf: HuggingFaceHub, lists: CuratedLists) -> dict[str, Any]:
    config = lists.catalog()
    curated: list[dict[str, Any]] = []
    for family, model in config.curated():
        item: dict[str, Any] = {"family": family, "repo": model.repo, "api": None, "error": None}
        try:
            item["api"] = hf.model(model.repo)
            if item["api"]["id"] != model.repo:
                context.log.warning(f"{model.repo} is now {item['api']['id']}: update catalog.yml")
        except HttpError as err:
            # A renamed or deleted repository: reported, and counted by the checks.
            item["error"] = str(err)
            context.log.warning(f"{model.repo}: {err}")
        curated.append(item)

    discovered: list[dict[str, Any]] = []
    rules = config.discovery
    if rules.enabled:
        candidates = hf.list_gguf_models(sort="trendingScore", limit=rules.look_at)
        bases = {
            (cat.summary(c["api"])["baseModel"] or c["api"]["id"]).lower() for c in curated if c["api"] is not None
        }
        for pick in cat.drop_covered(cat.discover(candidates, rules, config), bases, rules.max_models):
            try:
                discovered.append({"family": pick["family"], "repo": pick["repo"], "api": hf.model(pick["repo"])})
            except HttpError as err:
                context.log.warning(f"{pick['repo']}: {err}")

    context.add_output_metadata(
        {
            "curated": len(curated),
            "curated missing": MetadataValue.json([c["repo"] for c in curated if c["api"] is None]),
            "discovered": MetadataValue.json([d["repo"] for d in discovered]),
        }
    )
    return {"fetchedAt": _now(), "curated": curated, "discovered": discovered}


@asset(
    group_name="sources",
    kinds={"api"},
    description=(
        "The shape of each model (layers, heads, context, experts…), read from the GGUF "
        "header of a mid-size variant with an HTTP range request."
    ),
)
def gguf_headers(
    context: AssetExecutionContext, hf: HuggingFaceHub, hf_model_repos: dict[str, Any]
) -> dict[str, Any]:
    headers: dict[str, Any] = {}
    gated_skipped: list[str] = []
    for item in [*hf_model_repos["curated"], *hf_model_repos["discovered"]]:
        api = item["api"]
        if api is None:
            continue
        repo = api["id"]
        if cat.is_gated(api) and not hf.has_token:
            # Gated: access must be granted first. Its page stays listed, its shape unknown.
            gated_skipped.append(repo)
            headers[repo] = {"path": None, "meta": None, "error": "gated"}
            continue
        result: dict[str, Any] = {"path": None, "meta": None, "error": "no GGUF file"}
        for path in cat.header_candidates(group_variants(api.get("siblings") or [])):
            try:
                meta = parse_metadata(hf.read_header(repo, path))
            except (HttpError, GgufError) as err:
                result = {"path": path, "meta": None, "error": str(err)}
                if isinstance(err, HttpError) and err.status in (401, 403):
                    break  # every file of the repo answers the same
                continue
            if meta["blockCount"] is not None and meta["kind"] != "adapter" and not is_drafter_meta(meta):
                result = {"path": path, "meta": meta, "error": None}
                break
            result = {"path": path, "meta": None, "error": "not a model header"}
        headers[repo] = result
    read = sum(1 for h in headers.values() if h["meta"] is not None)
    context.add_output_metadata(
        {
            "headers read": read,
            "unreadable": MetadataValue.json(
                {r: h["error"] for r, h in headers.items() if h["meta"] is None and h["error"] != "gated"}
            ),
            "gated, not read": MetadataValue.json(gated_skipped),
        }
    )
    return headers


@asset(
    group_name="catalog",
    kinds={"python"},
    description="Catalog entries in the shape of catalog-<version>.json: curated first, then discovered.",
)
def model_catalog(
    context: AssetExecutionContext,
    hf_model_repos: dict[str, Any],
    gguf_headers: dict[str, Any],
    lists: CuratedLists,
) -> dict[str, Any]:
    config = lists.catalog()
    by_repo = {m.repo: m for _, m in config.curated()}
    models: list[dict[str, Any]] = []
    for item in hf_model_repos["curated"]:
        api = item["api"]
        if api is None:
            continue
        curated = by_repo[item["repo"]]
        models.append(
            cat.entry(
                api,
                family=item["family"],
                curated=True,
                uses=list(curated.uses),
                note=curated.note,
                meta=(gguf_headers.get(api["id"]) or {}).get("meta"),
                policy=config.licenses,
                overrides=dict(curated.capabilities),
            )
        )
    discovered = []
    for item in hf_model_repos["discovered"]:
        api = item["api"]
        caps = cat.capabilities(api)
        discovered.append(
            cat.entry(
                api,
                family=item["family"],
                curated=False,
                uses=cat.discovered_uses(api, caps),
                note=cat.DISCOVERED_NOTE,
                meta=(gguf_headers.get(api["id"]) or {}).get("meta"),
                policy=config.licenses,
            )
        )
    discovered.sort(key=lambda m: m["summary"]["downloads"], reverse=True)
    models += discovered
    # A repository without a single GGUF file cannot be offered: leave it out, loudly.
    empty = [m["id"] for m in models if not m["variants"]]
    models = [m for m in models if m["variants"]]
    if empty:
        context.log.warning(f"no GGUF variant, left out: {empty}")
    context.add_output_metadata(
        {
            "models": len(models),
            "curated": sum(m["curated"] for m in models),
            "discovered": sum(not m["curated"] for m in models),
            "without variants": MetadataValue.json(empty),
            "families": len({m["family"] for m in models}),
        }
    )
    return {
        "source": {**HUGGINGFACE, "items": len(models), "updatedAt": hf_model_repos["fetchedAt"]},
        "curatedListed": len(by_repo),
        "curatedResolved": sum(1 for m in models if m["curated"]),
        "models": models,
    }
