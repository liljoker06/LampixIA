"""Where things go, from the environment, with defaults for a local build."""

from __future__ import annotations

import os
from dataclasses import dataclass
from pathlib import Path

MLOPS_DIR = Path(__file__).resolve().parents[2]


@dataclass(frozen=True)
class Settings:
    out_dir: Path = MLOPS_DIR / "dist" / "site"  # becomes the GitHub Pages site
    storage_dir: Path = MLOPS_DIR / "dist" / "storage"  # each asset's value, as JSON
    cache_dir: Path | None = MLOPS_DIR / ".cache" / "http"  # None: no HTTP cache (CI)
    versions_path: Path = MLOPS_DIR / "versions.yml"
    catalog_path: Path = MLOPS_DIR / "catalog.yml"
    base_url: str = "https://liljoker06.github.io/LampixIA/"
    version: str = ""  # empty: the UTC date
    now: str = ""  # empty: the real clock
    keep_previous: bool = True

    @classmethod
    def from_env(cls) -> Settings:
        """`LAMPIX_FEED_OUT`, `LAMPIX_FEED_STORAGE`, `LAMPIX_HTTP_CACHE` (a folder, or `off`)."""
        env = os.environ
        defaults = cls()
        cache = env.get("LAMPIX_HTTP_CACHE")
        return cls(
            out_dir=Path(env["LAMPIX_FEED_OUT"]) if env.get("LAMPIX_FEED_OUT") else defaults.out_dir,
            storage_dir=Path(env["LAMPIX_FEED_STORAGE"]) if env.get("LAMPIX_FEED_STORAGE") else defaults.storage_dir,
            cache_dir=None if cache == "off" else Path(cache) if cache else defaults.cache_dir,
            base_url=env.get("LAMPIX_FEED_BASE_URL") or defaults.base_url,
        )
