"""Grouping GGUF files into variants: the cases of crates/lampix-hub/src/detail.rs."""

from lampix_mlops.lib.variants import group_variants, is_drafter_meta


def sibling(path: str, size: int) -> dict:
    return {"rfilename": path, "size": size}


def test_groups_split_files_and_skips_auxiliary_ones() -> None:
    files = [
        sibling("README.md", 1),
        sibling("Q8_0/Qwen-Q8_0-00002-of-00002.gguf", 20),
        sibling("Q8_0/Qwen-Q8_0-00001-of-00002.gguf", 30),
        sibling("Qwen-Q4_K_M.gguf", 25),
        sibling("mmproj-F16.gguf", 2),
        sibling("MTP/mtp-Qwen-Q8_0.gguf", 3),
        sibling("MTP/dflash-Qwen-Q4_K_M.gguf", 1),
        sibling("Qwen-Repair-LoRA.gguf", 1),
        sibling("DeepSeek-V4.1-Flash-DSpark.gguf", 8),
        sibling("Qwen-mtp-Q8_0.gguf", 3),
    ]
    variants = group_variants(files)
    assert [(v["quant"], v["size"], len(v["files"])) for v in variants] == [("Q4_K_M", 25, 1), ("Q8_0", 50, 2)]
    assert "00001-of" in variants[1]["files"][0]["path"]


def test_keeps_the_sha256_of_lfs_files() -> None:
    [variant] = group_variants([{"rfilename": "m-Q4_0.gguf", "size": 5, "lfs": {"sha256": "ab" * 32}}])
    assert variant["files"] == [{"path": "m-Q4_0.gguf", "size": 5, "sha256": "ab" * 32}]


def test_drafter_headers_do_not_describe_the_model() -> None:
    assert is_drafter_meta({"architecture": "dflash"})
    assert is_drafter_meta({"architecture": "eagle3"})
    assert not is_drafter_meta({"architecture": "qwen3moe"})
    assert not is_drafter_meta({"architecture": None})


def test_disambiguates_identical_labels() -> None:
    files = [sibling("a-7b-Q4_K_M.gguf", 1), sibling("b-7b-Q4_K_M.gguf", 2)]
    assert [v["quant"] for v in group_variants(files)] == ["a-7b-Q4_K_M", "b-7b-Q4_K_M"]

    same_names = [sibling("x/m-Q4_K_M.gguf", 1), sibling("y/m-Q4_K_M.gguf", 2)]
    assert [v["quant"] for v in group_variants(same_names)] == ["x/m-Q4_K_M", "y/m-Q4_K_M"]
