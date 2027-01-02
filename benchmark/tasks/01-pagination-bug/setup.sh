#!/usr/bin/env bash
# Bug fix: `paginate` returns the wrong slice and the wrong page count.
. "$(dirname "$0")/../_lib.sh"
bench_init_repo "$1"
mkdir -p shop tests
cat > README.md <<'MD'
# shop

Tiny catalogue helpers. Run the tests with `python3 -m unittest -q`.
MD
cat > shop/__init__.py <<'PY'
PY
cat > shop/paging.py <<'PY'
"""Paging for catalogue listings. Pages are numbered from 1."""
import math


def page_count(total, size):
    """Number of pages needed for `total` items, `size` per page (0 items: 0 pages)."""
    if size <= 0:
        raise ValueError("size must be positive")
    return math.floor(total / size)


def paginate(items, page, size):
    """Items on page `page` (1-based). A page past the end is empty."""
    if page < 1:
        raise ValueError("page must be at least 1")
    start = page * size
    return items[start:start + size]
PY
cat > tests/__init__.py <<'PY'
PY
cat > tests/test_paging.py <<'PY'
import unittest

from shop.paging import page_count, paginate


class PagingTest(unittest.TestCase):
    def test_first_page(self):
        self.assertEqual(paginate(list(range(10)), 1, 3), [0, 1, 2])

    def test_last_partial_page(self):
        self.assertEqual(paginate(list(range(10)), 4, 3), [9])

    def test_past_the_end(self):
        self.assertEqual(paginate(list(range(10)), 5, 3), [])

    def test_page_count(self):
        self.assertEqual(page_count(10, 3), 4)
        self.assertEqual(page_count(9, 3), 3)
        self.assertEqual(page_count(0, 3), 0)

    def test_invalid(self):
        with self.assertRaises(ValueError):
            paginate([1], 0, 3)
        with self.assertRaises(ValueError):
            page_count(1, 0)


if __name__ == "__main__":
    unittest.main()
PY
bench_commit
