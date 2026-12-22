"""Reads the metadata at the start of a GGUF file.

A port of `crates/djinio-hub/src/gguf.rs`: the architecture keys sit in the first
few kilobytes, before the (large) tokenizer arrays, so half a megabyte read with an
HTTP range request is enough to size a model without downloading it.
"""

from __future__ import annotations

import struct
from typing import Any

# GGUF value types.
UINT8, INT8, UINT16, INT16, UINT32, INT32, FLOAT32, BOOL, STRING, ARRAY, UINT64, INT64, FLOAT64 = range(13)

_SCALARS: dict[int, tuple[int, str]] = {
    UINT8: (1, "<B"),
    INT8: (1, "<b"),
    BOOL: (1, "<B"),
    UINT16: (2, "<H"),
    INT16: (2, "<h"),
    UINT32: (4, "<I"),
    INT32: (4, "<i"),
    FLOAT32: (4, "<f"),
    UINT64: (8, "<Q"),
    INT64: (8, "<q"),
    FLOAT64: (8, "<d"),
}

# Keys of the catalog's `meta` object, in the app's camelCase (`GgufMeta`).
META_KEYS = (
    "architecture",
    "kind",
    "name",
    "sizeLabel",
    "blockCount",
    "contextLength",
    "embeddingLength",
    "headCount",
    "headCountKv",
    "keyLength",
    "valueLength",
    "expertCount",
    "expertUsedCount",
    "attentionLayers",
)


class GgufError(ValueError):
    """The bytes are not a usable GGUF header."""


class _End(Exception):
    """The buffer ends here: keep what was read."""


class _Reader:
    def __init__(self, data: bytes) -> None:
        self.data = data
        self.pos = 0

    def take(self, n: int) -> bytes:
        end = self.pos + n
        if n < 0 or end > len(self.data):
            raise _End
        chunk = self.data[self.pos : end]
        self.pos = end
        return chunk

    def u32(self) -> int:
        return struct.unpack("<I", self.take(4))[0]

    def u64(self) -> int:
        return struct.unpack("<Q", self.take(8))[0]

    def string(self) -> str:
        return self.take(self.u64()).decode("utf-8", errors="replace")

    def uint(self, kind: int) -> int:
        """An unsigned integer of any width (negative values read as 0, floats as 0)."""
        if kind not in _SCALARS:
            raise _End
        size, fmt = _SCALARS[kind]
        value = struct.unpack(fmt, self.take(size))[0]
        if kind in (FLOAT32, FLOAT64):
            return 0
        return max(int(value), 0)

    def uint_list(self, kind: int) -> list[int]:
        """A scalar, or the items of an integer array."""
        if kind != ARRAY:
            return [self.uint(kind)]
        item = self.u32()
        count = self.u64()
        if item not in _SCALARS or count > 1 << 20:
            self.skip_items(item, count)
            return []
        return [self.uint(item) for _ in range(count)]

    def skip(self, kind: int) -> None:
        if kind == STRING:
            self.take(self.u64())
        elif kind == ARRAY:
            item = self.u32()
            self.skip_items(item, self.u64())
        elif kind in _SCALARS:
            self.take(_SCALARS[kind][0])
        else:
            raise _End

    def skip_items(self, item: int, count: int) -> None:
        if item in _SCALARS:
            self.take(count * _SCALARS[item][0])
            return
        for _ in range(count):
            self.skip(item)


def parse_metadata(data: bytes) -> dict[str, Any]:
    """Parses as much metadata as `data` holds; a truncated buffer is not an error.

    Returns the catalog's `meta` object: every key of `META_KEYS`, `None` when unknown.
    """
    r = _Reader(data)
    try:
        magic = r.take(4)
    except _End:
        magic = b""
    if magic != b"GGUF":
        raise GgufError("not a GGUF file")
    try:
        version = r.u32()
        if version < 2:
            raise GgufError(f"GGUF version {version} is not supported")
        r.u64()  # tensor count
        kv_count = r.u64()
    except _End:
        raise GgufError("truncated header") from None

    meta: dict[str, Any] = dict.fromkeys(META_KEYS)
    recurrent_layers: list[int] | None = None
    kv_heads_per_layer: list[int] | None = None
    full_attention_interval: int | None = None

    try:
        for _ in range(kv_count):
            key = r.string()
            kind = r.u32()
            arch = meta["architecture"] or ""
            field = key[len(arch) + 1 :] if arch and key.startswith(arch + ".") else ""

            if key == "general.architecture":
                meta["architecture"] = r.string()
            elif key == "general.type" and kind == STRING:
                meta["kind"] = r.string()
            elif key == "general.name":
                meta["name"] = r.string()
            elif key == "general.size_label":
                meta["sizeLabel"] = r.string()
            elif field == "block_count":
                meta["blockCount"] = r.uint(kind)
            elif field == "context_length":
                meta["contextLength"] = r.uint(kind)
            elif field == "embedding_length":
                meta["embeddingLength"] = r.uint(kind)
            elif field == "attention.head_count":
                meta["headCount"] = max(r.uint_list(kind), default=0)
            elif field == "attention.head_count_kv":
                heads = r.uint_list(kind)
                # Largest KV head count: some models vary it per layer.
                meta["headCountKv"] = max(heads) if heads else None
                if len(heads) > 1:
                    kv_heads_per_layer = heads
            elif field == "attention.key_length":
                meta["keyLength"] = r.uint(kind)
            elif field == "attention.value_length":
                meta["valueLength"] = r.uint(kind)
            elif field == "expert_count":
                meta["expertCount"] = r.uint(kind)
            elif field == "expert_used_count":
                meta["expertUsedCount"] = r.uint(kind)
            elif field == "attention.recurrent_layers":
                recurrent_layers = r.uint_list(kind)
            elif field == "full_attention_interval":
                full_attention_interval = r.uint(kind)
            else:
                r.skip(kind)
    except _End:
        pass  # end of the buffer

    # Layers that keep a KV cache: hybrid models cache only their attention layers.
    if recurrent_layers is not None:
        meta["attentionLayers"] = sum(1 for flag in recurrent_layers if flag == 0)
    elif kv_heads_per_layer is not None:
        meta["attentionLayers"] = sum(1 for heads in kv_heads_per_layer if heads > 0)
    elif full_attention_interval is not None and meta["blockCount"] is not None:
        meta["attentionLayers"] = meta["blockCount"] // max(full_attention_interval, 1)
    else:
        meta["attentionLayers"] = meta["blockCount"]
    return meta


class GgufWriter:
    """A minimal GGUF header writer, for tests and fixtures."""

    def __init__(self) -> None:
        self._kvs = bytearray()
        self._count = 0

    def _key(self, key: str, kind: int) -> GgufWriter:
        raw = key.encode()
        self._kvs += struct.pack("<Q", len(raw)) + raw + struct.pack("<I", kind)
        self._count += 1
        return self

    def string(self, key: str, value: str) -> GgufWriter:
        raw = value.encode()
        self._key(key, STRING)._kvs += struct.pack("<Q", len(raw)) + raw
        return self

    def u32(self, key: str, value: int) -> GgufWriter:
        self._key(key, UINT32)._kvs += struct.pack("<I", value)
        return self

    def f32(self, key: str, value: float) -> GgufWriter:
        self._key(key, FLOAT32)._kvs += struct.pack("<f", value)
        return self

    def u32_array(self, key: str, values: list[int]) -> GgufWriter:
        self._key(key, ARRAY)._kvs += struct.pack("<IQ", UINT32, len(values))
        for v in values:
            self._kvs += struct.pack("<I", v)
        return self

    def strings(self, key: str, values: list[str]) -> GgufWriter:
        self._key(key, ARRAY)._kvs += struct.pack("<IQ", STRING, len(values))
        for v in values:
            raw = v.encode()
            self._kvs += struct.pack("<Q", len(raw)) + raw
        return self

    def build(self) -> bytes:
        return b"GGUF" + struct.pack("<IQQ", 3, 0, self._count) + bytes(self._kvs)
