# Djinio data feed (`mlops/`)

A small [Dagster](https://dagster.io) project that builds, once a day, the two
files the app reads to stay current without an update:

- **versions**: release cycles, support and end-of-life dates of about 500
  products (languages, frameworks, databases, operating systems), from
  [endoflife.date](https://endoflife.date).
- **catalog**: a reviewed list of open-weight GGUF models, with their
  variants, file sizes, shape (read from the GGUF header), capabilities and
  license, from [Hugging Face](https://huggingface.co).

Both are published as static JSON on GitHub Pages:
`https://liljoker06.github.io/LampixIA/data/v1/manifest.json`.
Nothing is trained here, and no model weights are downloaded: only the API
answers and the first 512 KiB of one file per model.

## Layout

```
mlops/
  pyproject.toml          package, pinned dependencies, [tool.dagster], pytest
  requirements.lock       every package with its PyPI hashes (scripts/lock.py)
  versions.yml            endoflife.date URL, extra aliases, check thresholds
  catalog.yml             the curated models, discovery rules, open licenses
  scripts/lock.py         regenerates requirements.lock from pyproject.toml
  src/lampix_mlops/
    definitions.py        the code location: assets, checks, job, schedule
    assets/               versions.py, catalog.py, feed.py
    checks.py             asset checks (all blocking)
    resources.py          HTTP client with disk cache, Hugging Face, the feed
    io_manager.py         JSON IO manager (intermediate assets on disk)
    config.py             pydantic models for the two YAML files
    settings.py           paths and environment variables
    cli.py                python -m lampix_mlops build | verify
    lib/                  pure functions: GGUF reader, quant naming, variants,
                          licenses, versions, catalog, the contract, index.html
  tests/                  pytest, offline, on recorded answers in fixtures/
```

## Run it locally

Python 3.12 or later. Everything stays in `mlops/.venv` (gitignored).

```sh
cd mlops
python -m venv .venv
. .venv/bin/activate                      # Windows: .venv\Scripts\activate
pip install --require-hashes -r requirements.lock
pip install --no-deps -e .                # the package itself
pytest                                    # offline, a few seconds

python -m lampix_mlops build              # writes dist/site/, about 30 s
python -m lampix_mlops verify dist/site   # sizes, hashes and the contract
```

`build` options: `--out DIR`, `--storage DIR` (intermediate assets and
`build-report.json`), `--no-cache`, `--version V`, `--no-previous` (do not copy
the version currently online), `--verbose`. It exits with 1 if an asset fails
or a check fails at ERROR level.

HTTP answers are cached for 20 hours in `mlops/.cache/http/`, so a second build
makes no request. `LAMPIX_HTTP_CACHE=off` disables the cache.

With the Dagster UI:

```sh
pip install -e ".[ui]"                    # adds dagster-webserver
DAGSTER_HOME=$PWD/.dagster dagster dev    # http://127.0.0.1:3000
```

Then *Jobs → build_data_feed → Materialize all*. The `daily_data_feed`
schedule is defined but stopped: in this repository the daily run is the
GitHub Actions workflow.

Environment variables: `LAMPIX_FEED_OUT`, `LAMPIX_FEED_STORAGE`,
`LAMPIX_HTTP_CACHE` (a folder, or `off`), `LAMPIX_FEED_BASE_URL`, and
`HF_TOKEN` (optional, read at run time only, never written anywhere: without
it, gated repositories are listed but their GGUF header is not read).

After a dependency change in `pyproject.toml`, from an environment where the
new versions are installed: `python scripts/lock.py`.

## Asset graph

```
endoflife_products ──► software_versions
hf_model_repos ──► gguf_headers ──► model_catalog   (model_catalog also reads hf_model_repos)

build_info ─┬─► versions_file        ◄── software_versions
            ├─► catalog_file         ◄── model_catalog
            ├─► previous_feed_files
            └─► site_index           ◄── versions_file, catalog_file

data_feed_manifest ◄── build_info, versions_file, catalog_file,
                       site_index, previous_feed_files
```

Groups: `sources` (endoflife_products, hf_model_repos, gguf_headers),
`versions` (software_versions), `catalog` (model_catalog), `feed` (the rest).

- `build_info` reads the manifest online and picks the version: the UTC date,
  then `.2`, `.3`… for later builds the same day.
- `previous_feed_files` copies the previous version's files from the site after
  checking their size and SHA-256, so an app that read the old manifest a
  moment ago can still download what it names.
- `data_feed_manifest` is written last, once every check has passed. It has a
  freshness policy (warn after 26 h, fail after 30 h).

There are no partitions: each build is a full snapshot of both sources, and a
version is a whole build, not a slice of one.

## Checks

All are blocking: a failure at ERROR level stops the assets after it, so the
manifest is not written and nothing is published.

| Check | On | Fails when |
|---|---|---|
| `enough_products` | software_versions | fewer than `min_products` (300) |
| `latest_cycles_present` | software_versions | Python, Node.js or Rust has no cycle newer than its limit |
| `versions_follow_contract` | software_versions | a date, flag, alias or the order breaks the contract |
| `versions_built_today` | versions_file | the file is not today's |
| `catalog_sanity` | model_catalog | a model without variant, a file without size, or GGUF headers read for under 80 % of the models |
| `curated_models_resolved` | model_catalog | under 80 % of the curated repos found (ERROR); any missing above that is a WARN that does not block |
| `manifest_matches_files` | data_feed_manifest | a file is missing, too large (10 MB), or its size or hash differs |

## The published files

`data/v1/manifest.json` names the current `versions-<version>.json` and
`catalog-<version>.json` with their size and SHA-256, and the sources with
their licenses. The app reads the manifest, then downloads only the files whose
hash changed. Plain JSON, no compression: GitHub Pages already serves it
compressed. `index.html` describes the feed in a few lines. It has no scripts
and no cookies.

## Sources and licenses

| Source | What | License |
|---|---|---|
| endoflife.date API v1 | products and release cycles | MIT |
| Hugging Face Hub API | repo details, file sizes, GGUF headers | each model's own license, given in its entry |

A model counts as open (`license.open`) when its license is approved by the
OSI, or is a Creative Commons license without NC or ND, or is OpenMDW. Llama,
Gemma, RAIL and other custom licenses are listed with their name and link, but
not counted as open. The list is in `catalog.yml`.

## CI

- `.github/workflows/knowledge.yml`: every day at 03:41 UTC, and by hand.
  Installs the locked dependencies, runs the tests, builds, verifies, then
  deploys to GitHub Pages.
- `.github/workflows/mlops-ci.yml`: the tests, on every push that touches
  `mlops/`.
