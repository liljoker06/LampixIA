"""GGUF headers: the cases of crates/lampix-hub/src/gguf.rs, then real recorded headers."""

import pytest

from conftest import FIXTURES
from lampix_mlops.lib.gguf import META_KEYS, GgufError, GgufWriter, parse_metadata


def llama_like() -> bytes:
    return (
        GgufWriter()
        .string("general.architecture", "llama")
        .string("general.name", "Test 8B")
        .f32("general.sampling.temp", 0.7)
        .u32("llama.block_count", 32)
        .u32("llama.context_length", 131_072)
        .u32("llama.embedding_length", 4096)
        .u32("llama.attention.head_count", 32)
        .u32("llama.attention.head_count_kv", 8)
        .strings("tokenizer.ggml.tokens", ["a", "b", "c"])
        .build()
    )


def test_reads_a_dense_model() -> None:
    meta = parse_metadata(llama_like())
    assert set(meta) == set(META_KEYS)
    assert meta["architecture"] == "llama"
    assert meta["blockCount"] == 32
    assert meta["contextLength"] == 131_072
    assert meta["headCountKv"] == 8
    assert meta["attentionLayers"] == 32
    assert meta["expertCount"] is None


def test_keeps_what_it_read_from_a_truncated_buffer() -> None:
    data = llama_like()
    cut = data.index(b"llama.context_len")
    meta = parse_metadata(data[: cut + 5])
    assert meta["blockCount"] == 32
    assert meta["contextLength"] is None


def test_counts_only_attention_layers_of_hybrid_models() -> None:
    interval = (
        GgufWriter()
        .string("general.architecture", "qwen4exp")
        .u32("qwen4exp.block_count", 40)
        .u32("qwen4exp.attention.head_count", 16)
        .u32("qwen4exp.attention.head_count_kv", 2)
        .u32("qwen4exp.full_attention_interval", 4)
        .build()
    )
    assert parse_metadata(interval)["attentionLayers"] == 10

    flags = (
        GgufWriter()
        .string("general.architecture", "hybrid")
        .u32("hybrid.block_count", 4)
        .u32_array("hybrid.attention.recurrent_layers", [1, 1, 0, 1])
        .build()
    )
    assert parse_metadata(flags)["attentionLayers"] == 1

    per_layer = (
        GgufWriter()
        .string("general.architecture", "openelm")
        .u32("openelm.block_count", 3)
        .u32_array("openelm.attention.head_count_kv", [0, 4, 6])
        .build()
    )
    meta = parse_metadata(per_layer)
    assert (meta["headCountKv"], meta["attentionLayers"]) == (6, 2)


def test_rejects_non_gguf_data() -> None:
    with pytest.raises(GgufError, match="not a GGUF file"):
        parse_metadata(b"<html>")
    with pytest.raises(GgufError, match="version 1"):
        parse_metadata(b"GGUF\x01\0\0\0")
    with pytest.raises(GgufError, match="truncated"):
        parse_metadata(b"GGUF\x03")


@pytest.mark.parametrize(
    ("header", "expected"),
    [
        (
            "unsloth__Qwen3.5-0.8B-GGUF__Qwen3.5-0.8B-Q4_K_M.gguf.head",
            # A hybrid model: one layer in four keeps a KV cache.
            {"architecture": "qwen35", "blockCount": 24, "headCountKv": 2, "attentionLayers": 6},
        ),
        (
            "ggml-org__gpt-oss-20b-GGUF__gpt-oss-20b-MXFP4.gguf.head",
            {"architecture": "gpt-oss", "blockCount": 24, "expertCount": 32, "expertUsedCount": 4},
        ),
        (
            "lmstudio-community__Llama-3.2-1B-Instruct-GGUF__Llama-3.2-1B-Instruct-Q4_K_M.gguf.head",
            {"architecture": "llama", "blockCount": 16, "headCount": 32, "headCountKv": 8, "contextLength": 131072},
        ),
    ],
)
def test_reads_real_headers(header: str, expected: dict) -> None:
    meta = parse_metadata((FIXTURES / "gguf" / header).read_bytes())
    assert {k: meta[k] for k in expected} == expected
