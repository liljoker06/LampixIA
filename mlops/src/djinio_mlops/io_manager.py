"""Stores each asset's value as a JSON file: readable, diffable, no pickles."""

from __future__ import annotations

import json
import os
from pathlib import Path
from typing import Any

from dagster import ConfigurableIOManager, InputContext, MetadataValue, OutputContext


class JsonIOManager(ConfigurableIOManager):
    """`<base_dir>/<asset key>.json`, written atomically.

    Assets exchange plain JSON values (dicts and lists), so what Dagster stores is
    exactly what one can open and read when a build goes wrong.
    """

    base_dir: str

    def _path(self, context: OutputContext | InputContext) -> Path:
        return Path(self.base_dir, *context.asset_key.path).with_suffix(".json")

    def handle_output(self, context: OutputContext, obj: Any) -> None:
        path = self._path(context)
        path.parent.mkdir(parents=True, exist_ok=True)
        tmp = path.with_suffix(".json.tmp")
        tmp.write_text(json.dumps(obj, ensure_ascii=False, indent=1), encoding="utf-8")
        os.replace(tmp, path)
        context.add_output_metadata(
            {"stored at": MetadataValue.path(str(path)), "stored bytes": path.stat().st_size}
        )

    def load_input(self, context: InputContext) -> Any:
        return json.loads(self._path(context).read_text(encoding="utf-8"))
