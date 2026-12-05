#!/usr/bin/env bash
set -euo pipefail

# Ensures Rust stable (>= 1.98) and the requested target are available,
# reusing the preinstalled runner toolchain when possible to avoid slow
# rustup channel syncs.
#
# Usage: scripts/ci-ensure-rust.sh <rust-target> [--nightly]

target=${1:?missing rust target}
need_nightly=${2:-}
min_major=1
min_minor=98

has_min_stable() {
  local ver major minor
  ver=$(rustc +stable -V 2>/dev/null | sed -n 's/^rustc \([0-9]*\.[0-9]*\).*/\1/p' || true)
  [[ -n "$ver" ]] || return 1
  major=${ver%%.*}
  minor=${ver#*.}
  (( major > min_major || (major == min_major && minor >= min_minor) ))
}

if has_min_stable; then
  if ! rustup target list --toolchain stable --installed | tr -d '\r' | grep -qx "$target"; then
    rustup target add --toolchain stable "$target"
  fi
else
  rustup toolchain install stable --profile minimal --target "$target" --no-self-update
  rustup default stable
fi

if [[ "$need_nightly" == "--nightly" ]]; then
  if ! rustup toolchain list | tr -d '\r' | grep -q '^nightly' ||
     ! rustup target list --toolchain nightly --installed | tr -d '\r' | grep -qx "$target" ||
     ! rustup component list --toolchain nightly --installed | tr -d '\r' | grep -q '^rust-src'; then
    rustup toolchain install nightly --profile minimal --component rust-src --target "$target" --no-self-update
  fi
fi

if [[ -n "${GITHUB_OUTPUT:-}" ]]; then
  stable_key=$(rustc +stable -V | tr -d '\r' | awk '{print $2 "-" $3}' | tr -cd 'A-Za-z0-9._-')
  echo "stable_key=${stable_key}" >> "$GITHUB_OUTPUT"
  if [[ "$need_nightly" == "--nightly" ]]; then
    nightly_key=$(rustc +nightly -V | tr -d '\r' | awk '{print $2 "-" $3}' | tr -cd 'A-Za-z0-9._-')
    echo "nightly_key=${nightly_key}" >> "$GITHUB_OUTPUT"
  fi
fi
