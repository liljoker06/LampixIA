"""The validators find what would break the app."""

import json
from pathlib import Path

from djinio_mlops.lib.contract import catalog_problems, manifest_problems, sha256_file, versions_problems


def release(**fields: object) -> dict:
    base = {"cycle": "1", "codename": None, "releaseDate": "2026-01-01", "latest": "1.0", "latestDate": None,
            "lts": False, "support": None, "eol": "no"}
    return {**base, **fields}


def versions(*releases: dict, aliases: list | None = None) -> dict:
    product = {"id": "p", "name": "P", "aliases": aliases or [], "category": "lang", "url": "u", "releases": list(releases)}
    return {"schema": 1, "generatedAt": "2026-12-21T03:41:12Z", "products": [product]}


def test_accepts_a_valid_versions_file() -> None:
    assert versions_problems(versions(release(cycle="2", releaseDate="2026-06-01"), release())) == []


def test_rejects_bad_versions() -> None:
    assert versions_problems(versions(release(eol="maybe")))
    assert versions_problems(versions(release(releaseDate="2026-13-01")))
    assert versions_problems(versions(release(lts=1)))
    assert versions_problems(versions(release(), release(cycle="2", releaseDate="2026-06-01")))  # oldest first
    assert versions_problems(versions(release(), release()))  # same cycle twice
    assert versions_problems(versions(release(), aliases=["Py"]))
    assert versions_problems({"schema": 1, "products": []})


def model(**fields: object) -> dict:
    base = {
        "id": "o/m", "family": "f", "curated": True,
        "summary": dict.fromkeys(["id", "author", "name", "downloads", "likes", "lastModified", "createdAt", "params",
                                  "activeParams", "architecture", "contextLength", "license", "task", "baseModel", "gated"]),
        "variants": [{"quant": "Q4_K_M", "files": [{"path": "m.gguf", "size": 5, "sha256": None}], "size": 5}],
        "meta": None, "capabilities": {"tools": True, "vision": False, "reasoning": False},
        "uses": ["general"], "note": "A model.", "license": {"id": "mit", "name": "MIT", "url": "u", "open": True},
        "updatedAt": None,
    }
    return {**base, **fields}


def test_checks_catalog_entries() -> None:
    doc = lambda *models: {"schema": 1, "generatedAt": "2026-12-21T03:41:12Z", "models": list(models)}  # noqa: E731
    assert catalog_problems(doc(model())) == []
    assert catalog_problems(doc(model(variants=[])))
    assert catalog_problems(doc(model(variants=[{"quant": "Q", "files": [{"path": "m", "size": 0}], "size": 0}])))
    two = [{"quant": "B", "files": [{"path": "b", "size": 9}], "size": 9}, {"quant": "A", "files": [{"path": "a", "size": 1}], "size": 1}]
    assert catalog_problems(doc(model(variants=two)))  # not smallest first
    assert catalog_problems(doc(model(), model()))  # listed twice
    assert catalog_problems(doc(model(meta={"architecture": "x"})))  # incomplete meta


def write_feed(tmp: Path) -> Path:
    data = tmp / "data" / "v1"
    data.mkdir(parents=True)
    (data / "versions-2026-12-21.json").write_text(json.dumps(versions(release())), encoding="utf-8")
    (data / "catalog-2026-12-21.json").write_text(
        json.dumps({"schema": 1, "generatedAt": "2026-12-21T03:41:12Z", "models": [model()]}), encoding="utf-8"
    )
    files = {
        name: {"path": f"{name}-2026-12-21.json", "sha256": sha256_file(data / f"{name}-2026-12-21.json"),
               "size": (data / f"{name}-2026-12-21.json").stat().st_size}
        for name in ("versions", "catalog")
    }
    source = {"id": "s", "name": "S", "url": "u", "license": "MIT", "items": 1, "updatedAt": "t"}
    manifest = {"schema": 1, "version": "2026-12-21", "generatedAt": "2026-12-21T03:41:12Z", "files": files, "sources": [source]}
    (data / "manifest.json").write_text(json.dumps(manifest), encoding="utf-8")
    return data


def test_the_manifest_must_match_its_files(tmp_path: Path) -> None:
    data = write_feed(tmp_path)
    assert manifest_problems(data) == []
    assert manifest_problems(data, max_file_bytes=10)  # over the limit
    (data / "catalog-2026-12-21.json").write_text("{}", encoding="utf-8")
    problems = manifest_problems(data)
    assert any("SHA-256" in p for p in problems)
    (data / "versions-2026-12-21.json").unlink()
    assert any("missing" in p for p in manifest_problems(data))
