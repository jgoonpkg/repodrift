#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
# Quiet when passing; prints the whole output of the step that fails.
quiet() {
    local out
    out=$("$@" 2>&1) || { printf '%s\n' "$out" >&2; exit 1; }
}
quiet cargo fmt --check
quiet cargo clippy --quiet --message-format=short --all-targets -- -D warnings
quiet cargo test --quiet
