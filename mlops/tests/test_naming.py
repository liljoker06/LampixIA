"""The same cases as crates/djinio-hub/src/naming.rs: the catalog must label like the app."""

from djinio_mlops.lib.naming import family_from_name, params_from_name, quant_label, split_part, strip_split_suffix


def test_reads_quant_labels() -> None:
    assert quant_label("Qwen4-35B-A3B-UD-Q4_K_XL-00001-of-00002.gguf") == "UD-Q4_K_XL"
    assert quant_label("Q8_0/Qwen4-35B-A3B-Q8_0-00002-of-00002.gguf") == "Q8_0"
    assert quant_label("mistral-7b-instruct-v0.2.Q5_K_M.gguf") == "Q5_K_M"
    assert quant_label("Llama-3.2-1B-Instruct-IQ3_XXS.gguf") == "IQ3_XXS"
    assert quant_label("model-bf16.gguf") == "BF16"
    assert quant_label("gpt-oss-20b-mxfp4.gguf") == "MXFP4"
    assert quant_label("Model.i1-q4_k_m.gguf") == "Q4_K_M"
    assert quant_label("weird-name.gguf") == "weird-name"


def test_handles_split_suffixes() -> None:
    assert strip_split_suffix("A-Q8_0-00001-of-00003") == "A-Q8_0"
    assert strip_split_suffix("A-Q8_0") == "A-Q8_0"
    assert split_part("A-Q8_0-00002-of-00003") == 2
    assert split_part("A-Q8_0") is None


def test_reads_parameter_counts() -> None:
    assert params_from_name("unsloth/Qwen4-35B-A3B-GGUF") == (35_000_000_000, 3_000_000_000)
    assert params_from_name("Llama-3.2-1B-Instruct") == (1_000_000_000, None)
    assert params_from_name("Qwen2.5-Coder-1.5B") == (1_500_000_000, None)
    assert params_from_name("SmolLM2-360M-Instruct") == (360_000_000, None)
    assert params_from_name("Mixtral-8x7B-v0.1") == (56_000_000_000, None)
    assert params_from_name("gpt-oss-20b") == (20_000_000_000, None)
    assert params_from_name("phi-4") == (None, None)
    assert params_from_name("Modèle-é") == (None, None)  # no error on accents
    assert strip_split_suffix("modèle-été-00001-of-0000é") == "modèle-été-00001-of-0000é"


def test_names_a_family_from_a_repository() -> None:
    assert family_from_name("unsloth/Qwen4-35B-A3B-GGUF") == "Qwen4"
    assert family_from_name("gemma-4-26B-A4B-it-GGUF") == "gemma-4"
    assert family_from_name("Qwen3-Coder-30B-A3B-Instruct") == "Qwen3-Coder"
    assert family_from_name("gpt-oss-20b") == "gpt-oss"
    assert family_from_name("NVIDIA-Nemotron-3.5-Bolt-E4B-BF16") == "NVIDIA-Nemotron-3.5-Bolt-E4B"
