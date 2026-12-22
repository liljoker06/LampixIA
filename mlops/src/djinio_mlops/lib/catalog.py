"""From Hugging Face API answers to the entries of `catalog-<version>.json`.

Field names mirror the app's Rust structs (`crates/djinio-hub`): `ModelSummary`,
`Variant`, `RemoteFile` and `GgufMeta`, in camelCase.
"""

from __future__ import annotations

import re
from typing import Any

from ..config import CatalogConfig, Discovery, LicensePolicy
from .licenses import _first_string, license_info
from .naming import family_from_name, params_from_name
from .variants import group_variants, is_drafter_file

# Preferred quantizations for reading the header: mid-size, present in most repos.
_MID_QUANTS = ("Q4_K_M", "UD-Q4_K_XL", "Q4_K_S", "Q4_0", "MXFP4", "IQ4_XS", "Q5_K_M")
_THINKING = re.compile(r"<think>|\[THINK\]|enable_thinking|reasoning|thinking", re.IGNORECASE)
_TOOLS = re.compile(r"\btools?\b")


def is_gated(api: dict[str, Any]) -> bool:
    gated = api.get("gated")
    return gated is True or isinstance(gated, str)


def summary(api: dict[str, Any]) -> dict[str, Any]:
    """The app's `ModelSummary` (see `ApiModel::into_summary` in search.rs)."""
    repo = api["id"]
    author, _, name = repo.partition("/") if "/" in repo else ("", "", repo)
    gguf = api.get("gguf") or {}
    card = api.get("cardData") or {}
    named, active = params_from_name(name)
    total = gguf.get("total")
    # The name is the clearest source ("35B"); the GGUF total also counts vision
    # encoders and draft heads, and in a repo that ships a speculative drafter it
    # may be the drafter's own: unknown beats wrong.
    from_gguf = (
        total
        if isinstance(total, int)
        and total > 100_000_000
        and not any(is_drafter_file(s.get("rfilename", "")) for s in api.get("siblings") or [])
        else None
    )
    return {
        "id": repo,
        "author": author,
        "name": name,
        "downloads": int(api.get("downloads") or 0),
        "likes": int(api.get("likes") or 0),
        "lastModified": api.get("lastModified"),
        "createdAt": api.get("createdAt"),
        "params": named if named is not None else from_gguf,
        "activeParams": active,
        "architecture": gguf.get("architecture"),
        "contextLength": gguf.get("context_length"),
        "license": _first_string(card.get("license")),
        "task": api.get("pipeline_tag"),
        "baseModel": _first_string(card.get("base_model")),
        "gated": is_gated(api),
    }


def capabilities(api: dict[str, Any]) -> dict[str, bool]:
    template = (api.get("gguf") or {}).get("chat_template") or ""
    if isinstance(template, list):  # several named templates
        template = " ".join(t.get("template", "") for t in template if isinstance(t, dict))
    files = [s.get("rfilename", "").lower() for s in api.get("siblings") or []]
    return {
        "tools": bool(_TOOLS.search(template)),
        "vision": any("mmproj" in f.rsplit("/", 1)[-1] and f.endswith(".gguf") for f in files),
        "reasoning": bool(_THINKING.search(template)),
    }


def header_candidates(variants: list[dict[str, Any]], count: int = 3) -> list[str]:
    """First files of mid-size variants, best first: where to read the GGUF header.

    Every quantization of a model shares its shape, so any header would do; a
    mid-size one avoids the odd tiny or full-precision upload.
    """
    if not variants:
        return []
    middle = (len(variants) - 1) / 2

    def rank(item: tuple[int, dict[str, Any]]) -> tuple[int, float]:
        i, v = item
        preferred = _MID_QUANTS.index(v["quant"]) if v["quant"] in _MID_QUANTS else len(_MID_QUANTS)
        return preferred, abs(i - middle)

    ordered = sorted(enumerate(variants), key=rank)
    return [v["files"][0]["path"] for _, v in ordered[:count]]


def entry(
    api: dict[str, Any],
    *,
    family: str,
    curated: bool,
    uses: list[str],
    note: str,
    meta: dict[str, Any] | None,
    policy: LicensePolicy,
    overrides: dict[str, bool] | None = None,
) -> dict[str, Any]:
    files = [s.get("rfilename", "") for s in api.get("siblings") or []]
    return {
        "id": api["id"],
        "family": family,
        "curated": curated,
        "summary": summary(api),
        "variants": group_variants(api.get("siblings") or []),
        "meta": meta,
        "capabilities": {**capabilities(api), **(overrides or {})},
        "uses": uses,
        "note": note,
        "license": license_info(api.get("cardData"), api["id"], files, policy),
        "updatedAt": api.get("lastModified"),
    }


def discovered_uses(api: dict[str, Any], caps: dict[str, bool]) -> list[str]:
    name = api["id"].lower()
    uses = ["general"]
    if any(w in name for w in ("coder", "devstral", "codestral")):
        uses.append("coding")
    if caps["reasoning"]:
        uses.append("reasoning")
    if caps["vision"]:
        uses.append("vision")
    if caps["tools"]:
        uses.append("agents")
    return uses


DISCOVERED_NOTE = "Trending on Hugging Face and added automatically: not reviewed yet."


def discover(
    candidates: list[dict[str, Any]], rules: Discovery, catalog: CatalogConfig
) -> list[dict[str, Any]]:
    """Picks trending GGUF repositories worth listing that nobody curated yet.

    Rules, all required: a trusted author, an open license, enough downloads, a chat
    task, no excluded word in the name (fine-tunes that remove safety training,
    adapters…), and a base model that no curated or already picked entry covers.
    """
    curated = {m.repo.lower() for _, m in catalog.curated()}
    trusted = {a.lower() for a in rules.trusted_authors}
    excluded = [w.lower() for w in rules.exclude_words]
    seen_bases: set[str] = set()
    picked: list[dict[str, Any]] = []
    for c in candidates:
        repo = c.get("id", "")
        lowered = repo.lower()
        card = c.get("cardData") or {}
        base_model = _first_string(card.get("base_model")) or repo
        base = base_model.lower()
        lic = license_info(card, repo, [], catalog.licenses)
        if (
            lowered in curated
            or lowered.split("/", 1)[0] not in trusted
            or not lic["open"]
            or int(c.get("downloads") or 0) < rules.min_downloads
            or c.get("pipeline_tag") not in rules.tasks
            or any(w in lowered for w in excluded)
            or base in seen_bases
        ):
            continue
        seen_bases.add(base)
        picked.append({"repo": repo, "base": base, "family": family_from_name(base_model)})
    return picked


def drop_covered(picked: list[dict[str, Any]], curated_bases: set[str], limit: int) -> list[dict[str, Any]]:
    """Removes picks whose base model a curated entry already covers, then keeps `limit`."""
    return [p for p in picked if p["base"] not in curated_bases][:limit]
