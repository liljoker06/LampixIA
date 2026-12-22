"""The data contract of `data/v1/`, as code.

The app (`crates/djinio-knowledge`) reads these files; the asset checks and the
`verify` command both call these validators, so what is published is what is checked.
Each validator returns a list of problems: empty means valid.
"""

from __future__ import annotations

import hashlib
import json
import re
from datetime import date
from pathlib import Path
from typing import Any

from .gguf import META_KEYS

SCHEMA = 1
VERSION = re.compile(r"^\d{4}-\d{2}-\d{2}(\.\d+)?$")
ISO_DATE = re.compile(r"^\d{4}-\d{2}-\d{2}$")
ISO_TIME = re.compile(r"^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d+)?Z$")
SHA256 = re.compile(r"^[0-9a-f]{64}$")

PRODUCT_KEYS = ("id", "name", "aliases", "category", "url", "releases")
RELEASE_KEYS = ("cycle", "codename", "releaseDate", "latest", "latestDate", "lts", "support", "eol")
SUMMARY_KEYS = (
    "id",
    "author",
    "name",
    "downloads",
    "likes",
    "lastModified",
    "createdAt",
    "params",
    "activeParams",
    "architecture",
    "contextLength",
    "license",
    "task",
    "baseModel",
    "gated",
)
MODEL_KEYS = (
    "id",
    "family",
    "curated",
    "summary",
    "variants",
    "meta",
    "capabilities",
    "uses",
    "note",
    "license",
    "updatedAt",
)


def _is_date(value: Any) -> bool:
    if not isinstance(value, str) or not ISO_DATE.match(value):
        return False
    try:
        date.fromisoformat(value)
    except ValueError:
        return False
    return True


def _date_or_flag(value: Any) -> bool:
    return value is None or value in ("yes", "no") or _is_date(value)


def _keys(obj: Any, keys: tuple[str, ...], where: str) -> list[str]:
    if not isinstance(obj, dict):
        return [f"{where}: not an object"]
    missing = [k for k in keys if k not in obj]
    return [f"{where}: missing {', '.join(missing)}"] if missing else []


def versions_problems(doc: Any, *, limit: int = 20) -> list[str]:
    problems = _keys(doc, ("schema", "generatedAt", "products"), "versions")
    if problems:
        return problems
    if doc["schema"] != SCHEMA:
        problems.append(f"schema {doc['schema']!r}, expected {SCHEMA}")
    if not ISO_TIME.match(str(doc["generatedAt"])):
        problems.append(f"generatedAt {doc['generatedAt']!r} is not an ISO UTC time")
    seen: set[str] = set()
    for p in doc["products"]:
        where = f"product {p.get('id') if isinstance(p, dict) else p!r}"
        if bad := _keys(p, PRODUCT_KEYS, where):
            problems += bad
            continue
        if p["id"] in seen:
            problems.append(f"{where}: listed twice")
        seen.add(p["id"])
        if not all(isinstance(a, str) and a == a.lower() and " " not in a for a in p["aliases"]):
            problems.append(f"{where}: aliases must be lowercase words")
        cycles: set[str] = set()
        previous = None
        for r in p["releases"]:
            rw = f"{where} cycle {r.get('cycle') if isinstance(r, dict) else r!r}"
            if bad := _keys(r, RELEASE_KEYS, rw):
                problems += bad
                continue
            if r["cycle"] in cycles:
                problems.append(f"{rw}: listed twice")
            cycles.add(r["cycle"])
            for k in ("releaseDate", "latestDate"):
                if r[k] is not None and not _is_date(r[k]):
                    problems.append(f"{rw}: {k} {r[k]!r} is not an ISO date")
            for k in ("support", "eol"):
                if not _date_or_flag(r[k]):
                    problems.append(f"{rw}: {k} {r[k]!r} is not a date, yes, no or null")
            if not isinstance(r["lts"], bool):
                problems.append(f"{rw}: lts is not a boolean")
            if previous and r["releaseDate"] and r["releaseDate"] > previous:
                problems.append(f"{rw}: releases are not newest first")
            previous = r["releaseDate"] or previous
        if len(problems) >= limit:
            break
    return problems[:limit]


def catalog_problems(doc: Any, *, limit: int = 20) -> list[str]:
    problems = _keys(doc, ("schema", "generatedAt", "models"), "catalog")
    if problems:
        return problems
    if doc["schema"] != SCHEMA:
        problems.append(f"schema {doc['schema']!r}, expected {SCHEMA}")
    seen: set[str] = set()
    for m in doc["models"]:
        where = f"model {m.get('id') if isinstance(m, dict) else m!r}"
        if bad := _keys(m, MODEL_KEYS, where):
            problems += bad
            continue
        if m["id"] in seen:
            problems.append(f"{where}: listed twice")
        seen.add(m["id"])
        problems += _keys(m["summary"], SUMMARY_KEYS, f"{where} summary")
        if m["meta"] is not None:
            problems += _keys(m["meta"], META_KEYS, f"{where} meta")
        problems += _keys(m["capabilities"], ("tools", "vision", "reasoning"), f"{where} capabilities")
        problems += _keys(m["license"], ("id", "name", "url", "open"), f"{where} license")
        variants = m["variants"]
        if not variants:
            problems.append(f"{where}: no variant")
        sizes = [v.get("size", 0) for v in variants]
        if sizes != sorted(sizes):
            problems.append(f"{where}: variants are not smallest first")
        for v in variants:
            if not v.get("files") or v.get("size", 0) <= 0 or any(f.get("size", 0) <= 0 for f in v["files"]):
                problems.append(f"{where} {v.get('quant')}: empty file or size 0")
            elif v["size"] != sum(f["size"] for f in v["files"]):
                problems.append(f"{where} {v.get('quant')}: size is not the sum of its files")
        if not isinstance(m["note"], str) or not m["note"].strip():
            problems.append(f"{where}: no note")
        if len(problems) >= limit:
            break
    return problems[:limit]


def sha256_file(path: Path) -> str:
    digest = hashlib.sha256()
    with path.open("rb") as fh:
        for block in iter(lambda: fh.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def manifest_problems(data_dir: Path, *, max_file_bytes: int | None = None) -> list[str]:
    """Checks `manifest.json` against the files next to it, and their contents."""
    path = data_dir / "manifest.json"
    if not path.exists():
        return [f"{path} is missing"]
    try:
        manifest = json.loads(path.read_text(encoding="utf-8"))
    except json.JSONDecodeError as err:
        return [f"manifest.json is not JSON: {err}"]
    problems = _keys(manifest, ("schema", "version", "generatedAt", "files", "sources"), "manifest")
    if problems:
        return problems
    if manifest["schema"] != SCHEMA:
        problems.append(f"manifest schema {manifest['schema']!r}, expected {SCHEMA}")
    if not VERSION.match(str(manifest["version"])):
        problems.append(f"manifest version {manifest['version']!r} is not YYYY-MM-DD[.N]")
    if not ISO_TIME.match(str(manifest["generatedAt"])):
        problems.append(f"manifest generatedAt {manifest['generatedAt']!r} is not an ISO UTC time")
    validators = {"versions": versions_problems, "catalog": catalog_problems}
    if set(manifest["files"]) != set(validators):
        problems.append(f"manifest files {sorted(manifest['files'])}, expected {sorted(validators)}")
    for name, entry in manifest["files"].items():
        if bad := _keys(entry, ("path", "sha256", "size"), f"files.{name}"):
            problems += bad
            continue
        rel = str(entry["path"])
        if "/" in rel or "\\" in rel or rel.startswith("."):
            problems.append(f"files.{name}: path {rel!r} must be a plain file name")
            continue
        if f"-{manifest['version']}." not in rel:
            problems.append(f"files.{name}: {rel} does not carry version {manifest['version']}")
        file = data_dir / rel
        if not file.exists():
            problems.append(f"files.{name}: {rel} is missing")
            continue
        size = file.stat().st_size
        if size != entry["size"]:
            problems.append(f"files.{name}: size {size}, manifest says {entry['size']}")
        if not SHA256.match(str(entry["sha256"])) or sha256_file(file) != entry["sha256"]:
            problems.append(f"files.{name}: SHA-256 does not match")
        if max_file_bytes is not None and size > max_file_bytes:
            problems.append(f"files.{name}: {size} bytes, over the {max_file_bytes} limit")
        if name in validators:
            problems += validators[name](json.loads(file.read_text(encoding="utf-8")))
    for s in manifest["sources"]:
        problems += _keys(s, ("id", "name", "url", "license", "items", "updatedAt"), f"source {s.get('id')}")
    return problems
