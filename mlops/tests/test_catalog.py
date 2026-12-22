"""Catalog entries from Hugging Face answers: summary, capabilities, license, discovery."""

from conftest import FIXTURES, load
from djinio_mlops.config import load_catalog_config
from djinio_mlops.lib import catalog as cat
from djinio_mlops.lib.licenses import license_info
from djinio_mlops.lib.variants import group_variants

CONFIG = load_catalog_config(FIXTURES / "catalog.yml")


def test_reads_a_summary_like_the_app() -> None:
    s = cat.summary(load("hf/unsloth__Qwen3.5-0.8B-GGUF.json"))
    assert (s["author"], s["name"]) == ("unsloth", "Qwen3.5-0.8B-GGUF")
    assert s["params"] == 800_000_000
    assert s["activeParams"] is None
    assert s["license"] == "apache-2.0"
    assert s["baseModel"] == "Qwen/Qwen3.5-0.8B"
    assert s["gated"] is False


def test_ignores_the_gguf_total_when_the_repo_ships_a_drafter() -> None:
    api = {
        "id": "org/Big-Flash-GGUF",
        "gguf": {"total": 114925568000},
        "siblings": [{"rfilename": "Big-Flash-DSpark.gguf"}, {"rfilename": "Big-Flash-Q3_K.gguf"}],
    }
    assert cat.summary(api)["params"] is None


def test_reads_capabilities_from_the_template_and_files() -> None:
    assert cat.capabilities(load("hf/unsloth__Qwen3.5-0.8B-GGUF.json")) == {
        "tools": True,
        "vision": True,  # an mmproj file ships with it
        "reasoning": True,
    }
    assert cat.capabilities(load("hf/lmstudio-community__Llama-3.2-1B-Instruct-GGUF.json")) == {
        "tools": False,
        "vision": False,
        "reasoning": False,
    }
    mistral = {"gguf": {"chat_template": "{% if tools %}[AVAILABLE_TOOLS]{% endif %}[THINK]"}, "siblings": []}
    assert cat.capabilities(mistral) == {"tools": True, "vision": False, "reasoning": True}


def test_reads_the_header_of_a_mid_size_variant_first() -> None:
    variants = group_variants(load("hf/unsloth__Qwen3.5-0.8B-GGUF.json")["siblings"])
    candidates = cat.header_candidates(variants)
    assert candidates[0] == "Qwen3.5-0.8B-Q4_K_M.gguf"
    assert len(candidates) == 3


def test_names_licenses_and_says_which_are_open() -> None:
    policy = CONFIG.licenses
    assert license_info({"license": "apache-2.0"}, "o/r", [], policy) == {
        "id": "apache-2.0",
        "name": "Apache 2.0",
        "url": "https://www.apache.org/licenses/LICENSE-2.0",
        "open": True,
    }
    llama = license_info({"license": "llama3.2"}, "o/r", [], policy)
    assert (llama["name"], llama["open"]) == ("Llama 3.2 Community License", False)
    # "other" with a name: the name is the id; a relative link points into the repo.
    custom = license_info({"license": "other", "license_name": "openmdw-1.1", "license_link": "LICENSE"}, "o/r", [], policy)
    assert custom == {"id": "openmdw-1.1", "name": "openmdw-1.1", "url": "https://huggingface.co/o/r/blob/main/LICENSE", "open": True}
    assert license_info(None, "o/r", ["LICENSE.md"], policy)["url"] == "https://huggingface.co/o/r/blob/main/LICENSE.md"
    assert license_info(None, "o/r", [], policy)["id"] == "unknown"


def test_discovery_applies_every_rule() -> None:
    candidates = load("hf/trending.json") + [
        # Same base model as a curated entry: covered already.
        {"id": "ggml-org/Qwen3.5-0.8B-GGUF", "downloads": 10**6, "pipeline_tag": "image-text-to-text",
         "cardData": {"license": "apache-2.0", "base_model": "Qwen/Qwen3.5-0.8B"}},
    ]
    picked = cat.discover(candidates, CONFIG.discovery, CONFIG)
    repos = [p["repo"] for p in picked]
    # nvidia (trusted, OpenMDW) and unsloth's Qwen4 pass; the others fail a rule:
    # AtomicChat and SC117 are not trusted, huihui-ai's is abliterated, NemoChonk's
    # license is "other", phonon is a speech model.
    assert repos == ["nvidia/NVIDIA-Nemotron-3.5-Bolt-E4B-4GB", "unsloth/Qwen4-35B-A3B-GGUF", "ggml-org/Qwen3.5-0.8B-GGUF"]
    kept = cat.drop_covered(picked, {"qwen/qwen3.5-0.8b"}, limit=10)
    assert [p["repo"] for p in kept] == repos[:2]
    assert cat.drop_covered(picked, set(), limit=1) == picked[:1]
    assert picked[0]["family"] == "NVIDIA-Nemotron-3.5-Bolt-E4B"


def test_an_entry_has_every_field_of_the_contract() -> None:
    api = load("hf/ggml-org__gpt-oss-20b-GGUF.json")
    e = cat.entry(api, family="gpt-oss", curated=True, uses=["general"], note="x.", meta=None,
                  policy=CONFIG.licenses, overrides={"vision": True})
    [variant] = e["variants"]
    assert variant["quant"] == "MXFP4"
    [file] = variant["files"]
    assert file["size"] == variant["size"] > 10**10
    assert len(file["sha256"]) == 64
    assert e["capabilities"]["vision"] is True  # the override wins
    assert e["updatedAt"] == api["lastModified"]
