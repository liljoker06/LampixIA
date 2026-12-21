"""The Dagster code location: assets, checks, the daily job and its schedule.

    dagster dev            # from mlops/, reads [tool.dagster] in pyproject.toml
    python -m djinio_mlops build
"""

from __future__ import annotations

from dagster import (
    AssetSelection,
    DefaultScheduleStatus,
    Definitions,
    ScheduleDefinition,
    define_asset_job,
)

from .assets.catalog import gguf_headers, hf_model_repos, model_catalog
from .assets.feed import (
    build_info,
    catalog_file,
    data_feed_manifest,
    previous_feed_files,
    site_index,
    versions_file,
)
from .assets.versions import endoflife_products, software_versions
from .checks import ALL_CHECKS
from .io_manager import JsonIOManager
from .resources import CuratedLists, DataFeed, HttpClient, HuggingFaceHub
from .settings import Settings

ALL_ASSETS = [
    endoflife_products,
    software_versions,
    hf_model_repos,
    gguf_headers,
    model_catalog,
    build_info,
    versions_file,
    catalog_file,
    previous_feed_files,
    site_index,
    data_feed_manifest,
]

# Everything, checks included: a build is a full snapshot of the sources.
build_data_feed = define_asset_job(
    "build_data_feed",
    selection=AssetSelection.all(),
    description="Fetches the sources, builds versions and catalog, checks them, then writes the manifest.",
)

# CI (GitHub Actions) runs the same job at the same time; this schedule is for a
# long-running Dagster deployment, so it starts stopped.
daily_data_feed = ScheduleDefinition(
    name="daily_data_feed",
    job=build_data_feed,
    cron_schedule="41 3 * * *",
    execution_timezone="UTC",
    default_status=DefaultScheduleStatus.STOPPED,
)


def build_definitions(settings: Settings | None = None, *, http: HttpClient | None = None) -> Definitions:
    """The definitions for `settings` (from the environment by default).

    `http` replaces the HTTP client: the tests pass one that replays recorded answers.
    """
    s = settings or Settings.from_env()
    http = http or HttpClient(cache_dir=str(s.cache_dir) if s.cache_dir else None)
    return Definitions(
        assets=ALL_ASSETS,
        asset_checks=ALL_CHECKS,
        jobs=[build_data_feed],
        schedules=[daily_data_feed],
        resources={
            "http": http,
            "hf": HuggingFaceHub(http=http),
            "lists": CuratedLists(versions_path=str(s.versions_path), catalog_path=str(s.catalog_path)),
            "feed": DataFeed(
                out_dir=str(s.out_dir),
                base_url=s.base_url,
                version=s.version,
                now=s.now,
                keep_previous=s.keep_previous,
            ),
            "io_manager": JsonIOManager(base_dir=str(s.storage_dir)),
        },
    )


defs = build_definitions()
