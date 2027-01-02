#!/usr/bin/env bash
# Multi-file refactor and bug fix: two callers duplicate a float-based discount rule.
. "$(dirname "$0")/../_lib.sh"
bench_init_repo "$1"
mkdir -p store tests
cat > README.md <<'MD'
# store

Checkout and invoice code. Prices are strings with two decimals ("19.99").
Run the tests with `python3 -m unittest -q`.
MD
: > store/__init__.py
cat > store/checkout.py <<'PY'
"""Cart totals shown at checkout."""


def cart_total(prices, member):
    total = sum(float(p) for p in prices)
    if member and total >= 100:
        total = total * 0.9
    elif total >= 200:
        total = total * 0.95
    return "%.2f" % total
PY
cat > store/invoice.py <<'PY'
"""Invoice lines. Must always agree with checkout."""


def invoice_total(lines, member):
    subtotal = 0.0
    for line in lines:
        subtotal += float(line["price"]) * line["qty"]
    if member and subtotal > 100:
        subtotal = subtotal * 0.9
    elif subtotal > 200:
        subtotal = subtotal * 0.95
    return str(round(subtotal, 2))
PY
: > tests/__init__.py
cat > tests/test_checkout.py <<'PY'
import unittest

from store.checkout import cart_total


class CheckoutTest(unittest.TestCase):
    def test_member_discount(self):
        self.assertEqual(cart_total(["60.00", "40.00"], True), "90.00")

    def test_no_discount(self):
        self.assertEqual(cart_total(["10.00"], False), "10.00")


if __name__ == "__main__":
    unittest.main()
PY
bench_commit
