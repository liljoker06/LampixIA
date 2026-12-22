"""The whole Dagster job, offline, on recorded answers."""

import json
from pathlib import Path

import pytest
from dagster import AssetCheckSeverity, DagsterInstance

from conftest import FIXTURES, ReplayHttp
from djinio_mlops.assets.feed import next_version
from djinio_mlops.cli import main
from djinio_mlops.definitions import build_definitions
from djinio_mlops.settings import Settings

NOW = "2026-12-21T03:41:12Z"


def settings(tmp: Path, name: str = "site", **overrides: object) -> Settings:
    values = {
        "out_dir": tmp / name,
        "storage_dir": tmp / f"{name}-storage",
        "cache_dir": None,
        "versions_path": FIXTURES / "versions.yml",
        "catalog_path": FIXTURES / "catalog.yml",
        "now": NOW,
        **overrides,
    }
    return Settings(**values)


def run(s: Settings, http: ReplayHttp):
    job = build_definitions(s, http=http).resolve_job_def("build_data_feed")
    with DagsterInstance.ephemeral() as instance:
        return job.execute_in_process(instance=instance, raise_on_error=False)


def checks(result) -> dict[str, tuple[bool, str]]:
    return {e.check_name: (e.passed, e.severity.value) for e in result.get_asset_check_evaluations()}


def read(path: Path) -> dict:
    return json.loads(path.read_text(encoding="utf-8"))


def test_builds_a_valid_feed(tmp_path: Path, replay: ReplayHttp) -> None:
    s = settings(tmp_path)
    result = run(s, replay)
    assert result.success

    results = checks(result)
    assert len(results) == 7
    # 4 of the 5 curated repositories exist: at the 80 % floor, a warning, not a failure.
    assert results.pop("curated_models_resolved") == (False, AssetCheckSeverity.WARN.value)
    assert all(passed for passed, _ in results.values()), results

    data = s.out_dir / "data" / "v1"
    manifest = read(data / "manifest.json")
    assert manifest["version"] == "2026-12-21"
    assert manifest["files"]["versions"]["path"] == "versions-2026-12-21.json"
    assert [src["id"] for src in manifest["sources"]] == ["endoflife", "huggingface"]
    assert sorted(p.name for p in data.iterdir()) == ["catalog-2026-12-21.json", "manifest.json", "versions-2026-12-21.json"]
    assert (s.out_dir / "index.html").read_text(encoding="utf-8").count("versions-2026-12-21.json") >= 1
    assert main(["verify", str(s.out_dir)]) == 0

    versions = read(data / "versions-2026-12-21.json")
    python = next(p for p in versions["products"] if p["id"] == "python")
    assert python["aliases"] == ["py", "cpython"]
    assert versions["generatedAt"] == NOW

    catalog = read(data / "catalog-2026-12-21.json")
    ids = [m["id"] for m in catalog["models"]]
    assert ids == [
        "unsloth/Qwen3.5-0.8B-GGUF",
        "ggml-org/gpt-oss-20b-GGUF",
        "lmstudio-community/Llama-3.2-1B-Instruct-GGUF",
        "HuggingFaceTB/SmolLM2-1.7B-Instruct-GGUF",
        "nvidia/NVIDIA-Nemotron-3.5-Bolt-E4B-4GB",  # discovered: curated first, then picks
    ]
    by_id = {m["id"]: m for m in catalog["models"]}
    assert [m["curated"] for m in catalog["models"]] == [True, True, True, True, False]
    assert by_id["unsloth/Qwen3.5-0.8B-GGUF"]["meta"]["attentionLayers"] == 6
    assert by_id["lmstudio-community/Llama-3.2-1B-Instruct-GGUF"]["license"]["open"] is False
    assert by_id["HuggingFaceTB/SmolLM2-1.7B-Instruct-GGUF"]["capabilities"]["tools"] is False
    nemotron = by_id["nvidia/NVIDIA-Nemotron-3.5-Bolt-E4B-4GB"]
    assert nemotron["license"]["id"] == "openmdw-1.1" and nemotron["license"]["open"]
    assert nemotron["note"].startswith("Trending")


def test_a_failed_check_stops_the_build_before_the_manifest(tmp_path: Path, replay: ReplayHttp) -> None:
    strict = tmp_path / "versions.yml"
    strict.write_text(
        (FIXTURES / "versions.yml").read_text(encoding="utf-8").replace("min_products: 5", "min_products: 1000"),
        encoding="utf-8",
    )
    s = settings(tmp_path, versions_path=strict)
    result = run(s, replay)
    assert not result.success
    assert checks(result)["enough_products"] == (False, AssetCheckSeverity.ERROR.value)
    data = s.out_dir / "data" / "v1"
    assert not (data / "manifest.json").exists()
    assert not (data / "versions-2026-12-21.json").exists()
    assert main(["verify", str(s.out_dir)]) == 1


def test_a_second_build_on_the_same_day_keeps_the_first(tmp_path: Path, replay: ReplayHttp) -> None:
    first = settings(tmp_path, "first")
    assert run(first, replay).success

    # The first build is now "live": the second one reads its manifest and files.
    second = settings(tmp_path, "second")
    assert run(second, ReplayHttp(live_site=str(first.out_dir))).success

    data = second.out_dir / "data" / "v1"
    manifest = read(data / "manifest.json")
    assert manifest["version"] == "2026-12-21.2"
    assert manifest["files"]["catalog"]["path"] == "catalog-2026-12-21.2.json"
    # The previous version's files stay served, unchanged, for apps that read the old manifest.
    for name in ("versions-2026-12-21.json", "catalog-2026-12-21.json"):
        assert (data / name).read_bytes() == (first.out_dir / "data" / "v1" / name).read_bytes()
    assert main(["verify", str(second.out_dir)]) == 0


@pytest.mark.parametrize(
    ("published", "expected"),
    [(None, "2026-12-21"), ("2026-12-20", "2026-12-21"), ("2026-12-21", "2026-12-21.2"), ("2026-12-21.2", "2026-12-21.3")],
)
def test_versions_count_builds_of_the_day(published: str | None, expected: str) -> None:
    assert next_version("2026-12-21", published) == expected


def test_the_code_location_loads() -> None:
    from dagster import Definitions

    from djinio_mlops.definitions import defs

    Definitions.validate_loadable(defs)
    assert defs.resolve_job_def("build_data_feed")
    schedule = defs.resolve_schedule_def("daily_data_feed")
    assert (schedule.cron_schedule, schedule.execution_timezone) == ("41 3 * * *", "UTC")
