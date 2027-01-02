#!/usr/bin/env bash
# Implement from a spec: `slugify` is a stub that raises NotImplementedError.
. "$(dirname "$0")/../_lib.sh"
bench_init_repo "$1"
mkdir -p textkit tests
cat > README.md <<'MD'
# textkit

Text helpers for URLs. Run the tests with `python3 -m unittest -q`.
MD
: > textkit/__init__.py
cat > textkit/slug.py <<'PY'
"""URL slugs."""


def slugify(text, max_length=50):
    """Turn `text` into a URL slug.

    Rules:
    - letters are lowercased; accents are removed ("Café" -> "cafe")
    - any run of characters that are not ASCII letters or digits becomes one "-"
    - no leading or trailing "-"
    - at most `max_length` characters, cut at a "-" boundary when possible, never ending in "-"
    - an empty result is "n-a"
    """
    raise NotImplementedError
PY
: > tests/__init__.py
cat > tests/test_slug.py <<'PY'
import unittest

from textkit.slug import slugify


class SlugTest(unittest.TestCase):
    def test_basic(self):
        self.assertEqual(slugify("Hello, World!"), "hello-world")


if __name__ == "__main__":
    unittest.main()
PY
bench_commit
