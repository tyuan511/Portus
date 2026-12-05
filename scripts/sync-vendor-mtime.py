#!/usr/bin/env python3
"""Set deterministic modification times on clean git-tracked files under vendor/.

GitHub Actions checkouts assign the current timestamp to every file, which
causes Cargo to treat path-patched crates under vendor/ and all downstream GPUI
crates as dirty even when their contents have not changed since the cached
build. Mapping each file's git blob SHA-1 to a fixed timestamp keeps unchanged
crates fresh across CI runs while changing the mtime whenever content changes.
"""

from __future__ import annotations

import os
import subprocess
import sys


def git_lines(args: list[str]) -> list[str]:
    out = subprocess.check_output(["git", *args], text=True)
    return [line for line in out.splitlines() if line]


def main() -> int:
    root = sys.argv[1] if len(sys.argv) > 1 else "vendor"
    if not os.path.isdir(root):
        return 0

    dirty = set(git_lines(["diff", "--name-only", "--", root]))
    dirty.update(git_lines(["diff", "--cached", "--name-only", "--", root]))

    updated = 0
    for line in git_lines(["ls-files", "-s", "--", root]):
        meta, path = line.split("\t", 1)
        if path in dirty or not os.path.isfile(path):
            continue
        blob_sha = meta.split()[1]
        # Spread timestamps deterministically across [2001-09-09, 2027-01-15].
        ts = 1_000_000_000 + (int(blob_sha[:8], 16) % 800_000_000)
        os.utime(path, (ts, ts))
        updated += 1

    print(f"Synced deterministic mtimes on {updated} tracked files in {root}/")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
