# Shared helpers for the fixture scripts. Sourced, never run on its own.
# Each fixture script is called as: setup.sh <new-repo-dir>. It writes every file itself
# (no downloads) and leaves one commit on `main`.
set -euo pipefail

bench_init_repo() {
  local repo="$1"
  if [ -e "$repo" ]; then
    echo "refusing to reuse existing path: $repo" >&2
    exit 1
  fi
  mkdir -p "$repo"
  cd "$repo"
  git init -q -b main
  git config user.email "benchmark@example.invalid"
  git config user.name "AAOP benchmark"
  git config commit.gpgsign false
  git config core.excludesFile /dev/null
}

bench_commit() {
  printf '__pycache__/\n*.pyc\n' > .gitignore
  git add -A
  git commit -q -m "Benchmark fixture"
}
