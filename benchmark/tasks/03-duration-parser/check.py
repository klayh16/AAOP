"""Hidden check: run from the worktree. Kept outside the repository so the agent cannot edit it."""
import contextlib
import io
import os
import sys
import unittest

sys.dont_write_bytecode = True  # the check must not add files to the artifact

sys.path.insert(0, os.getcwd())
from timer.cli import main  # noqa: E402
from timer.duration import parse_duration  # noqa: E402


def run(argv):
    out = io.StringIO()
    with contextlib.redirect_stdout(out):
        code = main(argv)
    return code, out.getvalue()


class Check(unittest.TestCase):
    def test_parse(self):
        self.assertEqual(parse_duration("90"), 90)
        self.assertEqual(parse_duration("45s"), 45)
        self.assertEqual(parse_duration("2m"), 120)
        self.assertEqual(parse_duration("1h30m"), 5400)
        self.assertEqual(parse_duration("1h2m3s"), 3723)
        self.assertEqual(parse_duration(" 1H "), 3600)

    def test_invalid(self):
        for bad in ["", "abc", "1x", "m", "1m1h", "1h1h", "-5", "1.5h"]:
            with self.subTest(bad=bad):
                with self.assertRaises(ValueError):
                    parse_duration(bad)

    def test_cli(self):
        self.assertEqual(run(["1h30m"]), (0, "countdown: 5400s\n"))
        code, out = run(["1x"])
        self.assertEqual(code, 2)
        self.assertIn("1x", out)
        self.assertEqual(run([])[0], 2)


if __name__ == "__main__":
    result = unittest.main(exit=False, verbosity=2).result
    suite = unittest.defaultTestLoader.discover("tests", top_level_dir=os.getcwd())
    own = unittest.TextTestRunner(verbosity=1).run(suite)
    sys.exit(0 if result.wasSuccessful() and own.wasSuccessful() and own.testsRun > 0 else 1)
