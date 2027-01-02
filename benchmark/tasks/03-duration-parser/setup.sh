#!/usr/bin/env bash
# New feature with error handling: parse "1h30m" style durations, wired into a CLI.
. "$(dirname "$0")/../_lib.sh"
bench_init_repo "$1"
mkdir -p timer tests
cat > README.md <<'MD'
# timer

A countdown helper. `python3 -m timer 90` prints the end time of a 90-second countdown.
Run the tests with `python3 -m unittest -q`.
MD
: > timer/__init__.py
cat > timer/__main__.py <<'PY'
import sys

from timer.cli import main

sys.exit(main(sys.argv[1:]))
PY
cat > timer/cli.py <<'PY'
"""Command line: `python3 -m timer <seconds>`."""


def main(argv):
    if len(argv) != 1:
        print("usage: python3 -m timer <seconds>")
        return 2
    try:
        seconds = int(argv[0])
    except ValueError:
        print(f"not a number of seconds: {argv[0]}")
        return 2
    print(f"countdown: {seconds}s")
    return 0
PY
: > tests/__init__.py
cat > tests/test_cli.py <<'PY'
import unittest

from timer.cli import main


class CliTest(unittest.TestCase):
    def test_seconds(self):
        self.assertEqual(main(["90"]), 0)

    def test_usage(self):
        self.assertEqual(main([]), 2)


if __name__ == "__main__":
    unittest.main()
PY
bench_commit
