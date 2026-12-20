# repodrift

Fast, deterministic code-to-doc drift checker for any git repository. Only two crates (`serde`, `serde_json`), zero API keys, runs in milliseconds.

## What it checks
- **Missing paths:** Scans `README.md`, `CONTRIBUTING.md`, `ARCHITECTURE.md`, and `docs/**/*.md` (skipping fenced code blocks) and verifies backticked relative paths and filenames exist in the repo.
- **Version / tag drift:** Compares `Cargo.toml` against `assets/Info.plist` when both exist, and warns when the matching `v<version>` git tag is behind `HEAD`.

## Usage
```bash
cargo run -- .
cargo run -- /path/to/any/repo --json
```

Exits `1` when errors (missing paths or version mismatches) are found; warnings (`tag_behind_head`) exit `0`.
