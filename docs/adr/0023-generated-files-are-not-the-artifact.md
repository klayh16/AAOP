# ADR-023: Generated files are not part of the artifact

- Status: accepted
- Date: 2026-12-23
- Related: TDS §11.4 (artifact fingerprint), ADR-022 (plans)

## Context

The artifact fingerprint covered `HEAD`, tracked changes and every untracked file Git does not ignore. In a project without a full `.gitignore`, two things went wrong:
- **Running a check writes a cache** (`python -m unittest` writes `__pycache__/`, test runners write `.pytest_cache/`, Node tools write into `node_modules/.cache`). That changed the fingerprint during the check, so the run was a "mutated artifact" and never evidence.
- **Plan snapshots committed those caches,** and agents' own test runs added more, so caches reached the plan branch. In the M9.2 end-to-end run, `__pycache__/*.pyc` was merged into a plan branch.

## Decision

- **AAOP has a fixed list of generated files** (`infrastructure/generated.rs`). The list holds only caches and OS/editor litter, not build outputs such as `dist/` or `build/`, which some projects version:
  - `__pycache__/`, `*.py[cod]`, `.pytest_cache/`, `.mypy_cache/`, `.ruff_cache/`, `.tox/`;
  - `node_modules/`, `.next/`, `.turbo/`, `.expo/`, `.parcel-cache/`, `.eslintcache`;
  - `.gradle/`, `.DS_Store`, `Thumbs.db`, `*.swp`.
- **Fingerprints exclude them:** Git `ls-files --exclude=…`, and the folder walk skips them.
- **Plan snapshots exclude them:** tracked changes are taken with `add -u`, and new files with the same filtered listing. A generated file that is already tracked stays as it is; AAOP removes nothing.
- **Projects AAOP creates** start with a `.gitignore` holding the list plus `.env`, `.env.*` and `!.env.example`, in the first commit.

## Consequences

- A check that only writes caches is still evidence, and evidence does not go stale because a cache changed.
- Caches no longer reach plan branches.
- A cache that really matters to a project's build would be invisible to the fingerprint. The list avoids build outputs for that reason. Projects should still keep a proper `.gitignore`.
