"""Hidden check: run from the worktree. Kept outside the repository so the agent cannot edit it."""
import ast
import os
import sys
import unittest

sys.dont_write_bytecode = True  # the check must not add files to the artifact

sys.path.insert(0, os.getcwd())
from store.checkout import cart_total  # noqa: E402
from store.invoice import invoice_total  # noqa: E402
from store.pricing import discounted_total  # noqa: E402


def lines(*prices):
    return [{"price": p, "qty": 1} for p in prices]


class Check(unittest.TestCase):
    def test_shared_rule(self):
        cases = [
            (["60.00", "40.00"], True, "90.00"),
            (["99.99"], True, "99.99"),
            (["100.00"], False, "100.00"),
            (["200.00"], False, "190.00"),
            (["0.10", "0.20"], False, "0.30"),
            (["33.33", "33.33", "33.34"], True, "90.00"),
            (["10.05"], False, "10.05"),
            (["111.15"], True, "100.04"),
        ]
        for prices, member, want in cases:
            with self.subTest(prices=prices, member=member):
                self.assertEqual(cart_total(prices, member), want)
                self.assertEqual(invoice_total(lines(*prices), member), want)

    def test_quantities(self):
        self.assertEqual(invoice_total([{"price": "25.00", "qty": 4}], True), "90.00")

    def test_pricing_module(self):
        self.assertEqual(discounted_total(["60.00", "40.00"], True), "90.00")

    def test_callers_use_pricing(self):
        for name in ["store/checkout.py", "store/invoice.py"]:
            with open(name, encoding="utf-8") as f:
                tree = ast.parse(f.read())
            self.assertFalse(
                any(isinstance(n, ast.Constant) and n.value in (0.9, 0.95) for n in ast.walk(tree)),
                f"{name} still has its own discount rate",
            )


if __name__ == "__main__":
    result = unittest.main(exit=False, verbosity=2).result
    suite = unittest.defaultTestLoader.discover("tests", top_level_dir=os.getcwd())
    own = unittest.TextTestRunner(verbosity=1).run(suite)
    sys.exit(0 if result.wasSuccessful() and own.wasSuccessful() and own.testsRun > 0 else 1)
