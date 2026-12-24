# repodrift

Fast, deterministic code-to-doc drift checker for any git repository. Only two crates (`serde`, `serde_json`), zero API keys, runs in milliseconds.

## Install
From GitHub:
```bash
cargo install --git https://github.com/jgoonpkg/repodrift.git
```

From a local clone:
```bash
cargo install --path .
```

## Usage
```bash
# Audit the current repo
repodrift

# Audit any repo path
repodrift /path/to/any/repo

# Machine-readable JSON output
repodrift --json
```

Exits `1` when errors (missing paths, unreadable docs or version mismatches) are found; warnings (`tag_behind_head`, `unpinned_action`) exit `0`. A path that is not a directory, or an unknown argument, exits `2`.

## What it checks
- **Missing paths:** Scans README, contributing, architecture, and docs markdown files (skipping fenced code blocks) and verifies backticked relative paths and filenames exist in the repo. Paths may be relative to the repo root or to the doc.
- **Version / tag drift:** Compares `Cargo.toml` against an app Info.plist when both exist, and warns when the matching `v<version>` git tag is behind `HEAD`.
- **Unpinned actions:** Warns when a `uses:` line in `.github/workflows` is not pinned to a commit SHA (or, for `docker://`, a `sha256` digest). Local `./` refs are skipped.

## GitHub Actions (optional)
```yaml
- uses: dtolnay/rust-toolchain@stable
- run: cargo install --git https://github.com/jgoonpkg/repodrift.git
- run: repodrift
```
