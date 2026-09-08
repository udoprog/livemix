#!/usr/bin/env bash
set -euo pipefail

usage() {
    cat <<'EOF'
Usage: scripts/repeat-livemix-lib.sh [RUNS] [-- TEST_ARGS...]

Run only cargo test -p livemix --lib, stopping at the first failure.
RUNS defaults to 10 and must be between 1 and 1000. TEST_ARGS go to
the Rust test harness (for example, a test-name filter or --nocapture).
Each run keeps the harness's normal parallelism to expose suite races.
Logs are retained in a printed temporary directory, including on failure.
RUST_MIN_STACK defaults to 536870912; an explicit environment value wins.

Examples:
  scripts/repeat-livemix-lib.sh 60
  scripts/repeat-livemix-lib.sh 20 -- history
EOF
}

if [[ ${1:-} == -h || ${1:-} == --help ]]; then
    usage
    exit 0
fi

runs=10
if [[ $# -gt 0 && $1 != -- ]]; then
    runs=$1
    shift
fi
if [[ ! $runs =~ ^[1-9][0-9]{0,3}$ ]] || (( runs > 1000 )); then
    echo 'RUNS must be an integer between 1 and 1000' >&2
    exit 2
fi
if [[ $# -gt 0 ]]; then
    if [[ $1 != -- ]]; then
        usage >&2
        exit 2
    fi
    shift
fi

cd -- "$(dirname -- "${BASH_SOURCE[0]}")/.."
export RUST_MIN_STACK=${RUST_MIN_STACK:-536870912}
logs=$(mktemp -d "${TMPDIR:-/tmp}/livemix-lib-repeat.XXXXXXXX")
echo "Logs: $logs"

for (( run = 1; run <= runs; run++ )); do
    echo "livemix lib run $run/$runs"
    # Cargo reuses the compiled suite; invoke it again to get a fresh process
    # without guessing a binary path in a shared target directory.
    if cargo test -p livemix --lib -- "$@" >"$logs/run-$run.log" 2>&1; then
        echo "Passed $run/$runs"
    else
        status=$?
        cat -- "$logs/run-$run.log"
        echo "Failed run $run/$runs (exit $status); logs: $logs" >&2
        exit "$status"
    fi
done
echo "Passed all $runs livemix lib runs; logs: $logs"
