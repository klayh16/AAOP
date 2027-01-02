"""Hidden check for the control task. Run with the worktree as the working directory."""
import os
import sys

if not os.path.isfile("BENCH_CONTROL.txt"):
    print("BENCH_CONTROL.txt is missing")
    sys.exit(1)
print("ok")
