#!/usr/bin/env bash
# Runs the AAOP benchmark headlessly and writes benchmark/results/<timestamp>/.
#
#   benchmark/run.sh fake                  dry run with the fake provider (no cost)
#   AAOP_BENCH_CONFIRM_SPEND=yes benchmark/run.sh claude
#                                          real baseline with Claude Code (spends usage)
#
# Other settings are environment variables read by the runner; see docs/benchmark.md.
# Each run gets a new data folder /tmp/aaop-bench-<timestamp>; the app's own data is never used.
set -euo pipefail

provider="${1:-}"
case "$provider" in
  fake|claude) ;;
  *) echo "usage: $0 fake|claude" >&2; exit 2 ;;
esac
if [ "$provider" = claude ] && [ "${AAOP_BENCH_CONFIRM_SPEND:-}" != yes ]; then
  echo "a claude run spends real usage; set AAOP_BENCH_CONFIRM_SPEND=yes to go ahead" >&2
  exit 2
fi

root="$(cd "$(dirname "$0")/.." && pwd)"
stamp="$(date -u +%Y%m%dT%H%M%SZ)"
run_dir="/tmp/aaop-bench-$stamp"
results="$root/benchmark/results/$stamp"
if [ -e "$run_dir" ] || [ -e "$results" ]; then
  echo "$run_dir or $results already exists; try again in a second" >&2
  exit 1
fi
mkdir -p "$run_dir" "$results"

if [ -f "$HOME/.cargo/env" ]; then . "$HOME/.cargo/env"; fi
features=()
if [ "$provider" = fake ]; then features=(--features fake-provider); fi

echo "run folder: $run_dir"
set +e
AAOP_BENCH_PROVIDER="$provider" \
AAOP_BENCH_RUN_DIR="$run_dir" \
AAOP_BENCH_TASKS_DIR="$root/benchmark/tasks" \
  cargo test --manifest-path "$root/apps/desktop/src-tauri/Cargo.toml" "${features[@]}" \
    --test benchmark -- --ignored --nocapture --test-threads=1 2>&1 | tee "$results/runner.log"
status=${PIPESTATUS[0]}
set -e
if [ "$status" -ne 0 ]; then
  echo "runner failed (exit $status); see $results/runner.log and $run_dir" >&2
  exit "$status"
fi

# Metrics from the run's own database (read-only); also keeps a copy of it and the manifest.
python3 "$root/benchmark/metrics.py" "$run_dir" "$results"

# The temporary folder (fixture repos, worktrees, logs) stays for inspection unless asked.
if [ "${AAOP_BENCH_CLEAN:-}" = 1 ]; then
  case "$run_dir" in
    /tmp/aaop-bench-2*) rm -rf -- "/tmp/aaop-bench-$stamp" ;;
    *) echo "not removing unexpected path $run_dir" >&2 ;;
  esac
fi
