"""Software versions: release cycles, support and end-of-life dates, from endoflife.date."""

from datetime import UTC, datetime
from typing import Any

from dagster import AssetExecutionContext, MetadataValue, asset

from ..lib.versions import to_products
from ..resources import CuratedLists, HttpClient

ENDOFLIFE = {
    "id": "endoflife",
    "name": "endoflife.date",
    "url": "https://endoflife.date",
    "license": "MIT",
}


@asset(
    group_name="sources",
    kinds={"api"},
    description="endoflife.date's full product list (API v1, one request), as received.",
)
def endoflife_products(context: AssetExecutionContext, http: HttpClient, lists: CuratedLists) -> dict[str, Any]:
    url = lists.versions().endoflife.url
    payload = http.get_json(url)
    fetched_at = datetime.now(UTC).strftime("%Y-%m-%dT%H:%M:%SZ")
    context.add_output_metadata(
        {
            "url": MetadataValue.url(url),
            "products": len(payload.get("result") or []),
            "api schema": payload.get("schema_version"),
            "generated at source": payload.get("generated_at"),
        }
    )
    return {"fetchedAt": fetched_at, "payload": payload}


@asset(
    group_name="versions",
    kinds={"python"},
    description="Products and their release cycles, newest first, in the shape of versions-<version>.json.",
)
def software_versions(
    context: AssetExecutionContext, endoflife_products: dict[str, Any], lists: CuratedLists
) -> dict[str, Any]:
    payload = endoflife_products["payload"]
    products = to_products(payload, lists.versions().aliases)
    source_time = payload.get("generated_at") or endoflife_products["fetchedAt"]
    updated_at = datetime.fromisoformat(source_time.replace("Z", "+00:00")).astimezone(UTC)
    releases = sum(len(p["releases"]) for p in products)
    sample = next((p for p in products if p["id"] == "python"), products[0] if products else {})
    context.add_output_metadata(
        {
            "products": len(products),
            "releases": releases,
            # Three releases are enough to see the shape; the full product is in the file.
            "sample": MetadataValue.json({**sample, "releases": sample.get("releases", [])[:3]}),
        }
    )
    return {
        "source": {**ENDOFLIFE, "items": len(products), "updatedAt": updated_at.strftime("%Y-%m-%dT%H:%M:%SZ")},
        "products": products,
    }
