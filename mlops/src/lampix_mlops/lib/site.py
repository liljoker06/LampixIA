"""The page at the root of the feed: what it is, what it holds, where it comes from."""

from __future__ import annotations

from html import escape
from typing import Any

REPO = "https://github.com/liljoker06/LampixIA"


def index_html(*, version: str, generated_at: str, files: dict[str, dict[str, Any]], sources: list[dict[str, Any]]) -> str:
    def size(n: int) -> str:
        return f"{n / 1_000_000:.1f} MB" if n >= 100_000 else f"{n / 1000:.0f} kB"

    rows = "\n".join(
        f'      <tr><td><a href="data/v1/{escape(f["path"])}">{escape(f["path"])}</a></td>'
        f"<td>{escape(desc)}</td><td>{size(f['size'])}</td></tr>"
        for f, desc in (
            (files["versions"], "Release cycles of software: latest version, support and end-of-life dates"),
            (files["catalog"], "Curated open-weight models in GGUF: quantizations, sizes, shape, license"),
        )
    )
    source_items = "\n".join(
        f'      <li><a href="{escape(s["url"])}">{escape(s["name"])}</a>: {s["items"]} items, '
        f"license: {escape(s['license'])}.</li>"
        for s in sources
    )
    return f"""<!DOCTYPE html>
<html lang="en">
<head>
  <meta charset="utf-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1" />
  <title>Djinio data feed</title>
  <style>
    body {{ font: 16px/1.5 system-ui, sans-serif; max-width: 46rem; margin: 2rem auto; padding: 0 1rem; color: #1f2328; }}
    code {{ background: #f6f8fa; padding: 0 .25rem; border-radius: 4px; }}
    table {{ border-collapse: collapse; width: 100%; }}
    td, th {{ border-bottom: 1px solid #d0d7de; padding: .4rem .5rem; text-align: left; vertical-align: top; }}
    small {{ color: #59636e; }}
  </style>
</head>
<body>
  <h1>Djinio data feed</h1>
  <p>
    Static data files for <a href="{REPO}">Djinio</a>, an open-source desktop app that
    runs open-weight models locally. Models are frozen at their training date: the app
    downloads these files once a day and reads them offline, so a model can tell which
    software versions are current and which models are worth trying.
  </p>
  <p>
    Built every day by <a href="{REPO}/tree/main/mlops">Dagster pipelines</a>, checked,
    then published here. Version <code>{escape(version)}</code>, generated {escape(generated_at)}.
  </p>
  <h2>Files</h2>
  <p>Start from <a href="data/v1/manifest.json"><code>data/v1/manifest.json</code></a>: it lists
  the current files with their size and SHA-256.</p>
  <table>
    <thead><tr><th>File</th><th>Contents</th><th>Size</th></tr></thead>
    <tbody>
{rows}
    </tbody>
  </table>
  <h2>Sources and licenses</h2>
  <ul>
{source_items}
  </ul>
  <p>
    Model weights are not hosted here: the catalog points to Hugging Face, and each model
    keeps its own license, shown in its entry.
  </p>
  <h2>Privacy</h2>
  <p>This site has no cookies, no analytics and no scripts. GitHub Pages serves it.</p>
  <p><small>The pipeline code is free software, under the GNU GPL v3 or later.</small></p>
</body>
</html>
"""
