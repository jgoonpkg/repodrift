#!/usr/bin/env bash
# Usage: ci/run.sh [lint|test|build|all]. Runs the same way locally and in CI.
# A project can replace any stage with scripts/<stage>.sh (scripts/verify.sh replaces lint and test).
# build leaves what should be released in ci-dist/.
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/.."
stage="${1:-all}"
step() { echo "==> $*"; "$@"; }
has_script() { node -e 'process.exit(require("./package.json").scripts?.[process.argv[1]] ? 0 : 1)' "$1"; }

kinds=()
[[ -f Cargo.toml ]] && kinds+=(rust)
[[ -f package.json ]] && kinds+=(node)
[[ -f pyproject.toml || -f requirements.txt ]] && kinds+=(python)
[[ -f go.mod ]] && kinds+=(go)
[[ -f Package.swift ]] && kinds+=(swift)

node_setup() {
    if [[ -f pnpm-lock.yaml ]]; then pm=pnpm; install=(pnpm install --frozen-lockfile)
    elif [[ -f yarn.lock ]]; then pm=yarn; install=(yarn install --frozen-lockfile)
    elif [[ -f package-lock.json ]]; then pm=npm; install=(npm ci)
    else pm=npm; install=(npm install)
    fi
    [[ $pm == npm ]] || command -v "$pm" >/dev/null || step corepack enable
    step "${install[@]}"
}
py=.ci-venv/bin/python
python_setup() {
    step python3 -m venv .ci-venv
    if [[ -f requirements.txt ]]; then step $py -m pip install -q -r requirements.txt; fi
    if [[ -f pyproject.toml ]]; then step $py -m pip install -q .; fi
}

lint_rust() { step cargo clippy --all-targets -- -D warnings; }
test_rust() { step cargo test; }
build_rust() {
    step cargo build --release
    find target/release -maxdepth 1 -type f -perm -u+x ! -name '*.*' -exec cp {} ci-dist/ \;
}
lint_node() { node_setup; if has_script lint; then step $pm run lint; fi; }
test_node() { node_setup; if has_script test; then step $pm run test; fi; }
build_node() {
    node_setup
    if has_script build; then step $pm run build; fi
    step npm pack --pack-destination ci-dist
}
lint_python() {
    python_setup
    step $py -m pip install -q ruff
    step $py -m ruff check --exclude .ci-venv .
}
test_python() {
    python_setup
    step $py -m pip install -q pytest
    # pytest exits 5 when a project has no tests yet.
    step $py -m pytest -q || { code=$?; [[ $code -eq 5 ]] || return $code; echo "No Python tests found."; }
}
build_python() {
    if [[ -f pyproject.toml ]]; then
        python_setup
        step $py -m pip install -q build
        step $py -m build --outdir ci-dist
    fi
}
lint_go() { step go vet ./...; }
test_go() { step go test -race ./...; }
build_go() { step go build -trimpath -o ci-dist/ ./...; }
lint_swift() { :; }
test_swift() { step swift test; }
build_swift() { step swift build -c release; }

run_stage() {
    local s=$1 k
    if [[ $s == build ]]; then rm -rf ci-dist; mkdir -p ci-dist; fi
    if [[ -f scripts/$s.sh ]]; then
        step bash "scripts/$s.sh"
    elif [[ -f scripts/verify.sh && $s != build ]]; then
        if [[ $s == test ]]; then step bash scripts/verify.sh; fi
    else
        if [[ ${#kinds[@]} -eq 0 ]]; then
            echo "Nothing recognised here. Add scripts/$s.sh." >&2
            exit 1
        fi
        for k in "${kinds[@]}"; do "${s}_$k"; done
    fi
    # There is always something to release: the source, if the build produced no files.
    if [[ $s == build && -z $(ls -A ci-dist) ]]; then
        step git archive --format=tar.gz -o ci-dist/source.tar.gz HEAD
    fi
}

case $stage in
    lint|test|build) run_stage "$stage" ;;
    all) for s in lint test build; do run_stage $s; done ;;
    *) echo "usage: $0 [lint|test|build|all]" >&2; exit 2 ;;
esac
echo "==> $stage passed."
