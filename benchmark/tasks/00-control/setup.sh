#!/usr/bin/env bash
# Harness control task (fake provider only): proves the runner sees a pass, a retry and an
# approval. The check passes once BENCH_CONTROL.txt exists.
. "$(dirname "$0")/../_lib.sh"
bench_init_repo "$1"
cat > README.md <<'MD'
# Control

Create `BENCH_CONTROL.txt` in the repository root.
MD
bench_commit
