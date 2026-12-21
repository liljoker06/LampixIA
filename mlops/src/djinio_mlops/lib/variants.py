"""Groups the GGUF files of a repository into quantized variants.

A port of `group_variants` and its helpers in `crates/djinio-hub/src/detail.rs`.
"""

from __future__ import annotations

import re
from collections import Counter
from typing import Any

from .naming import quant_label, split_part, strip_split_suffix

_DRAFTER_WORDS = ("draft", "dflash", "dspark", "eagle", "medusa")
_DRAFTER_ARCHS = ("dflash", "dspark", "eagle", "medusa", "mtp")


def _file_name(path: str) -> str:
    return path.lower().rsplit("/", 1)[-1]


def is_drafter_file(path: str) -> bool:
    """The small "drafter" models of speculative decoding (draft, MTP, DFlash, EAGLE…).

    Shipped next to the model, they are not a model to chat with.
    """
    lower = path.lower()
    file = _file_name(path)
    tokens = re.split(r"[-_.]", file.removesuffix(".gguf"))
    return (
        lower.split("/", 1)[0] == "mtp"
        or any(w in file for w in _DRAFTER_WORDS)
        or "mtp" in tokens
    )


def is_auxiliary(path: str) -> bool:
    """Files that ship next to the model but are not a model to load."""
    file = _file_name(path)
    return is_drafter_file(path) or any(w in file for w in ("mmproj", "imatrix", "lora", "adapter"))


def is_drafter_meta(meta: dict[str, Any]) -> bool:
    """Architectures of speculative-decoding drafters: their header says nothing about the model."""
    arch = (meta.get("architecture") or "").lower()
    return bool(arch) and arch.startswith(_DRAFTER_ARCHS)


def group_variants(siblings: list[dict[str, Any]]) -> list[dict[str, Any]]:
    """Groups GGUF files into variants, smallest first; split parts join their first part.

    `siblings` are Hugging Face API entries (`rfilename`, `size`, `lfs.sha256`).
    """
    groups: dict[str, list[dict[str, Any]]] = {}
    for s in siblings:
        path = s.get("rfilename") or ""
        if not path.endswith(".gguf") or is_auxiliary(path):
            continue
        stem = path.removesuffix(".gguf")
        groups.setdefault(strip_split_suffix(stem), []).append(
            {
                "path": path,
                "size": int(s.get("size") or 0),
                "sha256": (s.get("lfs") or {}).get("sha256"),
            }
        )

    variants: list[dict[str, Any]] = []
    for key in sorted(groups):
        files = sorted(groups[key], key=lambda f: split_part(f["path"].removesuffix(".gguf")) or 0)
        file_name = key.rsplit("/", 1)[-1]
        variants.append(
            {
                "quant": quant_label(f"{file_name}.gguf"),
                "files": files,
                "size": sum(f["size"] for f in files),
            }
        )

    # Two groups with the same label (several models in one repo): use their file
    # name, or their full path if the names also collide.
    for strip_dirs in (True, False):
        seen = Counter(v["quant"] for v in variants)
        for v in variants:
            if seen[v["quant"]] > 1:
                path = v["files"][0]["path"]
                name = path.rsplit("/", 1)[-1] if strip_dirs else path
                v["quant"] = strip_split_suffix(name.removesuffix(".gguf"))

    variants.sort(key=lambda v: v["size"])  # stable, like Rust's sort_by_key
    return variants
