"""The catalog's `license` object: id, display name, link and whether it is open."""

from __future__ import annotations

from typing import Any

from ..config import LicensePolicy

HF = "https://huggingface.co"


def _first_string(value: Any) -> str | None:
    if isinstance(value, str):
        return value
    if isinstance(value, list):
        return next((v for v in value if isinstance(v, str)), None)
    return None


def _absolute(link: str, repo: str) -> str:
    if link.startswith(("https://", "http://")):
        return link
    return f"{HF}/{repo}/blob/main/{link.lstrip('./')}"


def license_info(card: dict[str, Any] | None, repo: str, files: list[str], policy: LicensePolicy) -> dict[str, Any]:
    """Reads the license from a model card.

    Hugging Face uses `license: other` plus `license_name` for custom licenses
    (`llama3.1`, `gemma`, NVIDIA's…): the name is then the id.
    """
    card = card or {}
    raw = (_first_string(card.get("license")) or "unknown").strip().lower()
    if raw == "other":
        raw = (_first_string(card.get("license_name")) or "other").strip().lower()
    known = policy.known.get(raw)
    link = _first_string(card.get("license_link"))
    if link:
        url = _absolute(link, repo)
    elif known and known.url:
        url = known.url
    elif license_file := next((f for f in files if f.lower() in ("license", "license.md", "license.txt")), None):
        url = f"{HF}/{repo}/blob/main/{license_file}"
    else:
        url = f"{HF}/{repo}"
    return {
        "id": raw,
        "name": known.name if known else raw,
        "url": url,
        "open": raw in policy.open,
    }
