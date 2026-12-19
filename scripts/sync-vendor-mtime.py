#!/usr/bin/env python3
"""Keep unchanged vendor/ file mtimes warm across CI caches without hiding edits.

GitHub Actions checkouts assign the current timestamp to every file, which
causes Cargo to treat unchanged path-patched crates under vendor/ as dirty.
Previously this script mapped each blob SHA-1 to a fixed timestamp across
[2001, 2027], which could set a newly modified file's mtime *older* than a
cached .rlib so Cargo skipped recompiling it.

Instead, we persist the `{path: [blob_sha, mtime]}` manifest inside `target/`:
- If a file's blob SHA-1 matches the cached manifest, restore its saved mtime
  so unchanged crates stay fresh.
- If a file is new, changed, or no manifest exists yet, keep its current
  checkout mtime (strictly newer than cached artifacts) and record it.
"""

from __future__ import annotations

import json
import os
import subprocess
import sys
import time


def git_lines(args: list[str]) -> list[str]:
    out = subprocess.check_output(["git", *args], text=True)
    return [line for line in out.splitlines() if line]


def load_manifest(path: str) -> dict[str, tuple[str, float]]:
    if not os.path.isfile(path):
        return {}
    try:
        raw = json.loads(open(path, encoding="utf-8").read())
    except (OSError, ValueError):
        return {}
    if not isinstance(raw, dict):
        return {}
    out: dict[str, tuple[str, float]] = {}
    for k, v in raw.items():
        if isinstance(k, str) and isinstance(v, list) and len(v) == 2:
            sha, ts = v
            if isinstance(sha, str) and isinstance(ts, (int, float)):
                out[k] = (sha, float(ts))
    return out


def main() -> int:
    root = sys.argv[1] if len(sys.argv) > 1 else "vendor"
    if not os.path.isdir(root):
        return 0

    target_dir = "target"
    manifest_path = os.path.join(target_dir, ".vendor-mtimes.json")
    prev = load_manifest(manifest_path)

    dirty = set(git_lines(["diff", "--name-only", "--", root]))
    dirty.update(git_lines(["diff", "--cached", "--name-only", "--", root]))

    next_manifest: dict[str, list[object]] = {}
    restored = 0
    kept_new = 0
    now = time.time()

    for line in git_lines(["ls-files", "-s", "--", root]):
        meta, path = line.split("\t", 1)
        if path in dirty or not os.path.isfile(path):
            continue
        blob_sha = meta.split()[1]
        cached = prev.get(path)
        if cached is not None and cached[0] == blob_sha:
            ts = cached[1]
            os.utime(path, (ts, ts))
            next_manifest[path] = [blob_sha, ts]
            restored += 1
        else:
            ts = max(os.stat(path).st_mtime, now)
            os.utime(path, (ts, ts))
            next_manifest[path] = [blob_sha, ts]
            kept_new += 1

    os.makedirs(target_dir, exist_ok=True)
    with open(manifest_path, "w", encoding="utf-8") as f:
        json.dump(next_manifest, f, sort_keys=True)

    print(
        f"Synced {root}/ mtimes: {restored} unchanged restored, "
        f"{kept_new} new/changed kept fresh"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
