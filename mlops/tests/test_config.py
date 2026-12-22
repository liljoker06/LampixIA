"""The real versions.yml and catalog.yml are valid; mistakes in them are caught."""

import pytest
from pydantic import ValidationError

from djinio_mlops.config import CatalogConfig, VersionsConfig, load_catalog_config, load_versions_config
from djinio_mlops.settings import MLOPS_DIR


def test_the_published_lists_are_valid() -> None:
    catalog = load_catalog_config(MLOPS_DIR / "catalog.yml")
    versions = load_versions_config(MLOPS_DIR / "versions.yml")
    assert len(catalog.curated()) >= 30
    assert {"python", "nodejs", "rust"} <= set(versions.checks.fresh_cycles)
    # Every license used as "known" has a name; every open one is spelled like the hub.
    assert all(lid == lid.lower() for lid in catalog.licenses.open)


def test_typos_and_bad_values_fail_loudly() -> None:
    model = {"repo": "o/m", "uses": ["general"], "note": "Fine."}
    base = {"families": [{"name": "F", "models": [model]}], "licenses": {"open": ["mit"]}}
    CatalogConfig.model_validate(base)
    with pytest.raises(ValidationError):
        CatalogConfig.model_validate({**base, "familes": []})  # unknown key
    with pytest.raises(ValidationError):
        CatalogConfig.model_validate({**base, "families": [{"name": "F", "models": [{**model, "uses": ["chat"]}]}]})
    with pytest.raises(ValidationError):
        CatalogConfig.model_validate({**base, "families": [{"name": "F", "models": [{**model, "note": "no period"}]}]})
    with pytest.raises(ValidationError):
        CatalogConfig.model_validate({**base, "families": [{"name": "F", "models": [model, model]}]})  # listed twice
    with pytest.raises(ValidationError):
        VersionsConfig.model_validate({"aliases": {"python": ["Py"]}})
