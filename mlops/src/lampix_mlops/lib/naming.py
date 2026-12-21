"""What model and file names tell: quantization labels and parameter counts.

A line-for-line port of `crates/lampix-hub/src/naming.rs`, so the catalog labels
variants exactly as the app does.
"""

from __future__ import annotations

import re

_SPLIT = re.compile(r"-([0-9]{5})-of-([0-9]{5})$")


def strip_split_suffix(stem: str) -> str:
    """Removes `-00001-of-00003` from a split GGUF stem."""
    return _SPLIT.sub("", stem, count=1) if len(stem) > 15 else stem


def split_part(stem: str) -> int | None:
    """Part number of a split file (1 for `-00001-of-…`), `None` if not split."""
    match = _SPLIT.search(stem) if len(stem) > 15 else None
    return int(match.group(1)) if match else None


def _is_quant(token: str) -> bool:
    up = token.upper()
    if up in {"BF16", "F16", "F32", "FP16", "FP32", "FP8"}:
        return True
    if up.startswith(("MXFP4", "NVFP4")):
        return True
    for prefix in ("IQ", "TQ", "Q"):
        if up.startswith(prefix):
            rest = up[len(prefix) :]
            return bool(rest) and rest[0].isdigit() and all(c.isalnum() or c == "_" for c in rest)
    return False


def quant_label(file_name: str) -> str:
    """Quantization label of a GGUF file.

    `Qwen4-35B-A3B-UD-Q4_K_XL-00001-of-00002.gguf` → `UD-Q4_K_XL`,
    `mistral-7b-instruct.Q5_K_M.gguf` → `Q5_K_M`. Falls back to the file stem.
    """
    name = file_name.rsplit("/", 1)[-1]
    stem = strip_split_suffix(name.removesuffix(".gguf"))
    tokens = re.split(r"[-.]", stem)
    for i in range(len(tokens) - 1, -1, -1):
        if _is_quant(tokens[i]):
            quant = tokens[i].upper()
            if i > 0 and tokens[i - 1].upper() == "UD":
                return f"UD-{quant}"
            return quant
    return stem


def _count(token: str) -> int | None:
    """`7B`, `1.5B`, `360M`, `8x7B` → number of parameters."""
    experts, sep, rest = token.partition("x") if "x" in token else token.partition("X")
    if sep:
        try:
            factor = float(experts)
        except ValueError:
            return None
        number = rest
    else:
        factor, number = 1.0, token
    if not number:
        return None
    scale = {"B": 1e9, "b": 1e9, "M": 1e6, "m": 1e6, "T": 1e12, "t": 1e12}.get(number[-1])
    digits = number[:-1]
    if scale is None or not digits or not digits[0].isdigit():
        return None
    try:
        value = float(digits)
    except ValueError:
        return None
    return int(factor * value * scale)


def params_from_name(name: str) -> tuple[int | None, int | None]:
    """Parameter counts read from a model name.

    `Qwen4-35B-A3B` → (35 billion, 3 billion active), `SmolLM2-360M` → 360 million,
    `Mixtral-8x7B` → 56 billion.
    """
    name = name.rsplit("/", 1)[-1]
    total: int | None = None
    active: int | None = None
    # Not split on '.': "1.5B" is one token.
    for token in re.split(r"[-_ ]", name):
        if token[:1] in ("A", "a") and (n := _count(token[1:])) is not None:
            active = active if active is not None else n
        elif (n := _count(token)) is not None:
            total = total if total is not None else n
    return total, active


_NOT_FAMILY = re.compile(r"^(gguf|it|instruct|chat|hf|ud|qat)$", re.IGNORECASE)


def family_from_name(name: str) -> str:
    """A family name for a discovered repository: the name up to its size.

    `Qwen4-35B-A3B-GGUF` → `Qwen4`, `gemma-4-26B-A4B-it-GGUF` → `gemma-4`.
    """
    name = name.rsplit("/", 1)[-1]
    kept: list[str] = []
    for token in name.split("-"):
        if _count(token) is not None or _is_quant(token) or _NOT_FAMILY.match(token):
            break
        kept.append(token)
    return "-".join(kept) or name
