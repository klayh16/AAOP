"""Hidden check: run from the worktree. Kept outside the repository so the agent cannot edit it."""
import os
import sys
import unittest

sys.dont_write_bytecode = True  # the check must not add files to the artifact

sys.path.insert(0, os.getcwd())
from textkit.slug import slugify  # noqa: E402


class Check(unittest.TestCase):
    def test_basic(self):
        self.assertEqual(slugify("Hello, World!"), "hello-world")
        self.assertEqual(slugify("  many   spaces  "), "many-spaces")
        self.assertEqual(slugify("C++ & Rust: 2027"), "c-rust-2027")

    def test_accents(self):
        self.assertEqual(slugify("Café Crème"), "cafe-creme")
        self.assertEqual(slugify("Tiếng Việt"), "tieng-viet")

    def test_empty(self):
        self.assertEqual(slugify(""), "n-a")
        self.assertEqual(slugify("!!!"), "n-a")

    def test_length(self):
        s = slugify("alpha beta gamma delta", max_length=12)
        self.assertLessEqual(len(s), 12)
        self.assertEqual(s, "alpha-beta")
        self.assertEqual(slugify("abcdefghij", max_length=4), "abcd")
        self.assertFalse(slugify("ab cd ef", max_length=3).endswith("-"))


if __name__ == "__main__":
    result = unittest.main(exit=False, verbosity=2).result
    suite = unittest.defaultTestLoader.discover("tests", top_level_dir=os.getcwd())
    own = unittest.TextTestRunner(verbosity=1).run(suite)
    sys.exit(0 if result.wasSuccessful() and own.wasSuccessful() and own.testsRun > 0 else 1)
