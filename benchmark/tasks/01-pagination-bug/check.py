"""Hidden check: run from the worktree. Kept outside the repository so the agent cannot edit it."""
import os
import sys
import unittest

sys.dont_write_bytecode = True  # the check must not add files to the artifact

sys.path.insert(0, os.getcwd())
from shop.paging import page_count, paginate  # noqa: E402


class Check(unittest.TestCase):
    def test_pages(self):
        items = list(range(10))
        self.assertEqual(paginate(items, 1, 3), [0, 1, 2])
        self.assertEqual(paginate(items, 2, 3), [3, 4, 5])
        self.assertEqual(paginate(items, 4, 3), [9])
        self.assertEqual(paginate(items, 5, 3), [])
        self.assertEqual(paginate([], 1, 5), [])

    def test_counts(self):
        self.assertEqual(page_count(10, 3), 4)
        self.assertEqual(page_count(9, 3), 3)
        self.assertEqual(page_count(1, 50), 1)
        self.assertEqual(page_count(0, 3), 0)

    def test_errors(self):
        with self.assertRaises(ValueError):
            paginate([1], 0, 3)
        with self.assertRaises(ValueError):
            page_count(1, 0)


if __name__ == "__main__":
    result = unittest.main(exit=False, verbosity=2).result
    # The repository's own tests must pass too.
    suite = unittest.defaultTestLoader.discover("tests", top_level_dir=os.getcwd())
    own = unittest.TextTestRunner(verbosity=1).run(suite)
    sys.exit(0 if result.wasSuccessful() and own.wasSuccessful() and own.testsRun > 0 else 1)
