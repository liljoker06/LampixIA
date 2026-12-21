"""The curated lists, read from `versions.yml` and `catalog.yml` and validated.

Typos fail loudly (`extra="forbid"`): a misspelt key would otherwise be ignored and
the feed would silently lose what it was meant to contain.
"""

from __future__ import annotations

import re
from pathlib import Path
from typing import Literal

import yaml
from pydantic import BaseModel, ConfigDict, Field, field_validator, model_validator

# What a model is good at, as the hub shows it. A closed list, so the app can
# translate every value.
Use = Literal["general", "coding", "reasoning", "vision", "agents", "writing", "multilingual"]


class _Strict(BaseModel):
    model_config = ConfigDict(extra="forbid", frozen=True)


# --- versions.yml ---------------------------------------------------------------


class EndOfLife(_Strict):
    url: str = "https://endoflife.date/api/v1/products/full"


class VersionChecks(_Strict):
    min_products: int = 300
    # Product id → the newest release cycle must be younger than this many days.
    fresh_cycles: dict[str, int] = Field(default_factory=dict)


class VersionsConfig(_Strict):
    endoflife: EndOfLife = EndOfLife()
    # Product id → aliases added to endoflife.date's own (people say "py", "node", "k8s").
    aliases: dict[str, list[str]] = Field(default_factory=dict)
    checks: VersionChecks = VersionChecks()

    @field_validator("aliases")
    @classmethod
    def _lowercase_words(cls, value: dict[str, list[str]]) -> dict[str, list[str]]:
        for product, words in value.items():
            for word in words:
                if word != word.lower() or not re.fullmatch(r"[a-z0-9.][a-z0-9.+#_-]*", word):
                    raise ValueError(f"alias {word!r} of {product}: lowercase, one word")
        return value


# --- catalog.yml ----------------------------------------------------------------


class CuratedModel(_Strict):
    repo: str
    uses: list[Use]
    note: str
    # Overrides what the chat template says, for the few models it misleads (a model
    # that always thinks, with a template that never mentions it).
    capabilities: dict[Literal["tools", "vision", "reasoning"], bool] = Field(default_factory=dict)

    @field_validator("repo")
    @classmethod
    def _repo_id(cls, value: str) -> str:
        if not re.fullmatch(r"[\w.-]+/[\w.-]+", value):
            raise ValueError(f"{value!r} is not a Hugging Face repository id")
        return value

    @field_validator("note")
    @classmethod
    def _one_sentence(cls, value: str) -> str:
        value = " ".join(value.split())
        if not value.endswith(".") or len(value) > 160:
            raise ValueError(f"note {value!r}: one short sentence, ending with a period")
        return value


class Family(_Strict):
    name: str
    models: list[CuratedModel]


class Discovery(_Strict):
    """Rules that add trending GGUF repositories nobody listed yet (flagged `curated: false`)."""

    enabled: bool = True
    look_at: int = 100  # trending GGUF repositories read from the hub
    max_models: int = 10  # at most this many added per build
    min_downloads: int = 100_000
    trusted_authors: list[str] = Field(default_factory=list)
    tasks: list[str] = Field(default_factory=lambda: ["text-generation", "image-text-to-text"])
    exclude_words: list[str] = Field(default_factory=list)


class KnownLicense(_Strict):
    name: str
    url: str | None = None


class LicensePolicy(_Strict):
    # License ids counted as open (`license.open`); see catalog.yml for the reasons.
    open: frozenset[str]
    known: dict[str, KnownLicense] = Field(default_factory=dict)


class CatalogChecks(_Strict):
    min_curated_ratio: float = 0.8  # curated repositories that must resolve
    min_meta_ratio: float = 0.8  # ungated models whose GGUF header must be read
    max_file_mb: float = 10.0


class CatalogConfig(_Strict):
    families: list[Family]
    discovery: Discovery = Discovery()
    licenses: LicensePolicy
    checks: CatalogChecks = CatalogChecks()

    @model_validator(mode="after")
    def _unique_repos(self) -> CatalogConfig:
        repos = [m.repo for f in self.families for m in f.models]
        dupes = {r for r in repos if repos.count(r) > 1}
        if dupes:
            raise ValueError(f"listed twice: {sorted(dupes)}")
        return self

    def curated(self) -> list[tuple[str, CuratedModel]]:
        """(family, model) pairs, in the order of the file."""
        return [(f.name, m) for f in self.families for m in f.models]


def load_yaml(path: Path) -> dict:
    with path.open(encoding="utf-8") as fh:
        return yaml.safe_load(fh) or {}


def load_versions_config(path: Path) -> VersionsConfig:
    return VersionsConfig.model_validate(load_yaml(path))


def load_catalog_config(path: Path) -> CatalogConfig:
    return CatalogConfig.model_validate(load_yaml(path))
