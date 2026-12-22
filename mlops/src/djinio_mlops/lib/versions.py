"""From endoflife.date's API (v1) to the `products` of `versions-<version>.json`."""

from __future__ import annotations

from typing import Any


def _ended(date: str | None, ended: bool | None) -> str | None:
    """An ISO date when the source gives one, else "yes"/"no" from its boolean."""
    if date:
        return date
    if ended is None:
        return None
    return "yes" if ended else "no"


def to_release(r: dict[str, Any]) -> dict[str, Any]:
    latest = r.get("latest") or {}
    return {
        "cycle": str(r["name"]),
        "codename": r.get("codename") or None,
        "releaseDate": r.get("releaseDate"),
        "latest": latest.get("name") or None,
        "latestDate": latest.get("date") or None,
        "lts": bool(r.get("isLts")),
        # Products without an "active support" phase have no isEoas at all: unknown.
        "support": _ended(r.get("eoasFrom"), r.get("isEoas")) if "isEoas" in r or r.get("eoasFrom") else None,
        "eol": _ended(r.get("eolFrom"), r.get("isEol")),
    }


def to_product(p: dict[str, Any], extra_aliases: list[str]) -> dict[str, Any]:
    pid = p["name"]
    aliases: list[str] = []
    for alias in [*(p.get("aliases") or []), *extra_aliases]:
        alias = alias.strip().lower()
        if alias and alias != pid and alias not in aliases:
            aliases.append(alias)
    releases = [to_release(r) for r in p.get("releases") or []]
    # Newest first. The sort is stable: cycles released the same day keep the source's order.
    releases.sort(key=lambda r: r["releaseDate"] or "", reverse=True)
    return {
        "id": pid,
        "name": p.get("label") or pid,
        "aliases": aliases,
        "category": p.get("category"),
        "url": (p.get("links") or {}).get("html") or f"https://endoflife.date/{pid}",
        "releases": releases,
    }


def to_products(api: dict[str, Any], extra_aliases: dict[str, list[str]]) -> list[dict[str, Any]]:
    products = [to_product(p, extra_aliases.get(p["name"], [])) for p in api.get("result") or []]
    return sorted(products, key=lambda p: p["id"])
