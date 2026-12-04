#!/usr/bin/env bash
set -euo pipefail

# Builds the size-optimized Portus release binary using Rust nightly + build-std.
# Rebuilds std/core/alloc with opt-level="z", panic_immediate_abort, and stripped
# panic locations while preserving opt-level=3 on terminal & SSH hot-path crates.
#
# Usage: scripts/build-release.sh [rust-target]

target=${1:-$(rustc -vV | sed -n 's/^host: //p')}
toolchain=${PORTUS_RELEASE_TOOLCHAIN:-nightly}

if ! rustup toolchain list | grep -q "^${toolchain}"; then
  echo "Missing Rust toolchain '${toolchain}'. Install with:" >&2
  echo "  rustup toolchain install ${toolchain} --profile minimal --component rust-src --target ${target}" >&2
  exit 1
fi

rustflags="-Z unstable-options -C panic=immediate-abort -Z location-detail=none"
case "$target" in
  *-apple-darwin)
    rustflags="$rustflags -C link-arg=-Wl,-dead_strip"
    ;;
  *-unknown-linux-*)
    rustflags="$rustflags -C link-arg=-Wl,--gc-sections"
    ;;
esac

if [[ -n "${RUSTFLAGS:-}" ]]; then
  rustflags="$RUSTFLAGS $rustflags"
fi

RUSTFLAGS="$rustflags" cargo +"$toolchain" build \
  --locked \
  --release \
  --target "$target" \
  --bin Portus \
  -Z build-std=std,panic_abort \
  -Z build-std-features=optimize_for_size
