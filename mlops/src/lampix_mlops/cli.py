"""Command line: build the feed into a folder, or verify a folder before publishing it.

    python -m lampix_mlops build [--out DIR]
    python -m lampix_mlops verify DIR
"""

from __future__ import annotations

import argparse
import json
import shutil
import sys
import time
from dataclasses import replace
from pathlib import Path
from typing import Any

from dagster import AssetCheckSeverity, DagsterEventType, DagsterInstance

from .lib.contract import manifest_problems
from .settings import MLOPS_DIR, Settings

MAX_FILE_BYTES = 10_000_000


def _is_feed_folder(path: Path) -> bool:
    """Only a folder this tool made (or an empty one) may be emptied before a build."""
    if not path.exists() or not any(path.iterdir()):
        return True
    if (path / "data" / "v1" / "manifest.json").exists() or (path / "data" / "v1").is_dir():
        return True
    return path.resolve().is_relative_to((MLOPS_DIR / "dist").resolve())


def _empty(path: Path) -> None:
    """Empty `path`, keeping the folder itself: on Windows an open folder cannot be removed."""
    path.mkdir(parents=True, exist_ok=True)
    for child in path.iterdir():
        if child.is_dir() and not child.is_symlink():
            shutil.rmtree(child)
        else:
            child.unlink()


def _summary(result: Any, instance: DagsterInstance) -> dict[str, Any]:
    steps: dict[str, float] = {}
    for event in result.all_events:
        if event.event_type == DagsterEventType.STEP_SUCCESS and event.step_key:
            steps[event.step_key] = round(event.event_specific_data.duration_ms / 1000, 2)
    checks = [
        {
            "asset": e.asset_key.to_user_string(),
            "check": e.check_name,
            "passed": e.passed,
            "severity": e.severity.value,
            **({"metadata": {k: v.value for k, v in e.metadata.items()}} if not e.passed else {}),
        }
        for e in result.get_asset_check_evaluations()
    ]
    materialized = {}
    for event in result.get_asset_materialization_events():
        mat = event.materialization
        materialized[mat.asset_key.to_user_string()] = {
            k: v.value for k, v in mat.metadata.items() if isinstance(v.value, (int, float, str))
        }
    return {"success": result.success, "steps": steps, "checks": checks, "assets": materialized}


def build(args: argparse.Namespace) -> int:
    from .definitions import build_definitions

    settings = Settings.from_env()
    settings = replace(
        settings,
        out_dir=Path(args.out) if args.out else settings.out_dir,
        storage_dir=Path(args.storage) if args.storage else settings.storage_dir,
        cache_dir=None if args.no_cache else settings.cache_dir,
        version=args.version or "",
        keep_previous=not args.no_previous,
    )
    out = settings.out_dir
    if not _is_feed_folder(out):
        print(f"{out} is not empty and is not a feed folder: refusing to empty it", file=sys.stderr)
        return 2
    _empty(out)

    job = build_definitions(settings).resolve_job_def("build_data_feed")
    started = time.monotonic()
    with DagsterInstance.ephemeral() as instance:
        result = job.execute_in_process(
            run_config={"loggers": {"console": {"config": {"log_level": "DEBUG" if args.verbose else "INFO"}}}},
            instance=instance,
            raise_on_error=False,
        )
        report = _summary(result, instance)
    report["seconds"] = round(time.monotonic() - started, 1)
    failed = [c for c in report["checks"] if not c["passed"] and c["severity"] == AssetCheckSeverity.ERROR.value]
    warned = [c for c in report["checks"] if not c["passed"] and c["severity"] != AssetCheckSeverity.ERROR.value]

    report_path = settings.storage_dir / "build-report.json"
    report_path.parent.mkdir(parents=True, exist_ok=True)
    report_path.write_text(json.dumps(report, indent=2, default=str), encoding="utf-8")

    print(f"\n{'step':<46} seconds")
    for step, seconds in report["steps"].items():
        print(f"{step:<46} {seconds:>7}")
    print(f"\nchecks: {len(report['checks']) - len(failed) - len(warned)} passed, {len(warned)} warned, {len(failed)} failed")
    for c in warned + failed:
        print(f"  {c['severity']}: {c['asset']} / {c['check']}: {json.dumps(c.get('metadata'), default=str)[:400]}")
    print(f"report: {report_path}")
    if not result.success or failed:
        print("build FAILED: nothing to publish", file=sys.stderr)
        return 1
    print(f"site: {out} ({report['seconds']} s)")
    return 0


def verify(args: argparse.Namespace) -> int:
    site = Path(args.site)
    problems = manifest_problems(site / "data" / "v1", max_file_bytes=MAX_FILE_BYTES)
    if not (site / "index.html").exists():
        problems.append("index.html is missing")
    for p in problems:
        print(f"problem: {p}", file=sys.stderr)
    if problems:
        return 1
    manifest = json.loads((site / "data" / "v1" / "manifest.json").read_text(encoding="utf-8"))
    print(f"{site}: version {manifest['version']}, " + ", ".join(
        f"{name} {entry['path']} ({entry['size']} bytes)" for name, entry in manifest["files"].items()
    ))
    return 0


def main(argv: list[str] | None = None) -> int:
    parser = argparse.ArgumentParser(prog="lampix_mlops", description=__doc__.split("\n\n")[0])
    sub = parser.add_subparsers(dest="command", required=True)

    b = sub.add_parser("build", help="build the feed into a folder (default: mlops/dist/site)")
    b.add_argument("--out", help="site folder to (re)create")
    b.add_argument("--storage", help="where each asset's JSON value is kept (default: mlops/dist/storage)")
    b.add_argument("--no-cache", action="store_true", help="ask every source again (no HTTP cache)")
    b.add_argument("--version", help="force the feed version (default: the UTC date)")
    b.add_argument("--no-previous", action="store_true", help="do not copy the previous version's files")
    b.add_argument("--verbose", action="store_true", help="every Dagster event, not only INFO and above")
    b.set_defaults(func=build)

    v = sub.add_parser("verify", help="check a built site folder against the data contract")
    v.add_argument("site")
    v.set_defaults(func=verify)

    args = parser.parse_args(argv)
    return args.func(args)
