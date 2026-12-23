#!/usr/bin/env python3
"""Write the rolling Nucleonic update manifest (`nucleonic.json`) for one release."""

from __future__ import annotations

import argparse
import hashlib
import json
import re
from pathlib import Path
from typing import Any

TARGETS = ("macos-aarch64", "macos-x86_64", "linux-x86_64", "linux-aarch64")
KEPT_BUILDS = 20


def source_number(path: str, name: str) -> int:
    match = re.search(rf"pub const {name}: u32 = (\d+);", Path(path).read_text(encoding="utf-8"))
    if not match:
        raise ValueError(f"could not read {name} from {path}")
    return int(match.group(1))


def cargo_version() -> str:
    match = re.search(r'^version = "([^"]+)"', Path("Cargo.toml").read_text(encoding="utf-8"), re.M)
    if not match:
        raise ValueError("could not read the version from Cargo.toml")
    return match.group(1)


def build_manifest(
    *,
    build_id: str,
    commit: str,
    built_at: str,
    notes: str,
    asset_dir: Path,
    download_base: str,
    previous: dict[str, Any] | None,
) -> dict[str, Any]:
    assets = {}
    for target in TARGETS:
        name = f"nucleonic-{target}"
        digest = hashlib.sha256((asset_dir / name).read_bytes()).hexdigest()
        assets[target] = {"url": f"{download_base}/{name}", "sha256": digest}
    build = {
        "base_version": cargo_version(),
        "commit": commit,
        "built_at": built_at,
        "protocol": source_number("src/protocol/wire.rs", "PROTOCOL_VERSION"),
        "endpoint_generation": source_number(
            "src/protocol/endpoint.rs", "ENDPOINT_PROTOCOL_GENERATION"
        ),
        "assets": assets,
    }
    # Older clients look up their own build here when they set up an SSH machine.
    builds = {build_id: build}
    for old_id, old in ((previous or {}).get("builds") or {}).items():
        if len(builds) < KEPT_BUILDS:
            builds.setdefault(old_id, old)
    return {
        "channel": "preview",
        "build_id": build_id,
        "notes": notes.strip() or f"Nucleonic build {build_id}",
        **build,
        "builds": builds,
    }


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    for name in ("build-id", "commit", "built-at", "download-base"):
        parser.add_argument(f"--{name}", required=True)
    parser.add_argument("--notes-file", type=Path, required=True)
    parser.add_argument("--asset-dir", type=Path, required=True)
    parser.add_argument("--previous", type=Path)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    previous = None
    if args.previous and args.previous.is_file():
        previous = json.loads(args.previous.read_text(encoding="utf-8"))
    manifest = build_manifest(
        build_id=args.build_id,
        commit=args.commit,
        built_at=args.built_at,
        notes=args.notes_file.read_text(encoding="utf-8"),
        asset_dir=args.asset_dir,
        download_base=args.download_base,
        previous=previous,
    )
    args.output.write_text(json.dumps(manifest, indent=2) + "\n", encoding="utf-8")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
