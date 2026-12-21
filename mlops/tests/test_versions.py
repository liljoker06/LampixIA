"""From endoflife.date's API to the versions contract."""

from conftest import load
from lampix_mlops.lib.contract import versions_problems
from lampix_mlops.lib.versions import to_product, to_products, to_release


def cycle(**fields: object) -> dict:
    base = {"name": "1.0", "codename": None, "releaseDate": "2026-01-01", "isLts": False, "isEol": False,
            "eolFrom": None, "latest": {"name": "1.0.3", "date": "2026-02-01"}}
    return {**base, **fields}


def test_maps_dates_and_flags() -> None:
    r = to_release(cycle(isEoas=False, eoasFrom="2027-01-01", eolFrom="2028-01-01", isLts=True))
    assert r == {
        "cycle": "1.0", "codename": None, "releaseDate": "2026-01-01", "latest": "1.0.3",
        "latestDate": "2026-02-01", "lts": True, "support": "2027-01-01", "eol": "2028-01-01",
    }


def test_turns_booleans_into_yes_and_no() -> None:
    assert to_release(cycle(isEol=True))["eol"] == "yes"  # ended, no date
    assert to_release(cycle(isEol=False))["eol"] == "no"  # no end planned
    assert to_release(cycle(isEoas=True))["support"] == "yes"
    assert to_release(cycle(isEoas=False))["support"] == "no"


def test_support_is_unknown_when_the_product_has_no_such_phase() -> None:
    assert to_release(cycle())["support"] is None


def test_survives_a_missing_latest_version() -> None:
    r = to_release(cycle(latest=None, codename=""))
    assert (r["latest"], r["latestDate"], r["codename"]) == (None, None, None)


def test_merges_aliases_and_sorts_releases_newest_first() -> None:
    product = {
        "name": "nodejs", "label": "Node.js", "aliases": ["node"], "category": "framework",
        "links": {"html": "https://endoflife.date/nodejs"},
        "releases": [cycle(name="20", releaseDate="2023-04-18"), cycle(name="26", releaseDate="2026-05-05")],
    }
    p = to_product(product, ["Node", "node.js", "nodejs"])
    assert p["aliases"] == ["node", "node.js"]  # lowercase, no duplicate, not the id itself
    assert [r["cycle"] for r in p["releases"]] == ["26", "20"]


def test_the_recorded_answer_follows_the_contract() -> None:
    products = to_products(load("endoflife_products_full.json"), {})
    assert [p["id"] for p in products] == sorted(p["id"] for p in products)
    assert versions_problems({"schema": 1, "generatedAt": "2026-12-21T03:41:12Z", "products": products}) == []
    python = next(p for p in products if p["id"] == "python")
    assert python["releases"][0]["cycle"] == "3.15"
