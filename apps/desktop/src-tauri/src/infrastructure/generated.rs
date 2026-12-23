//! Files tools generate on their own (caches, OS and editor litter). They are not part of a
//! task's artifact (ADR-023): fingerprints and plan snapshots leave them out, so a check that
//! writes a cache is still evidence and caches never reach a plan branch.
//!
//! Only caches are listed, not build outputs such as `dist/` or `build/`, which some projects
//! keep under version control.

/// Git ignore patterns.
pub const GENERATED_PATTERNS: &[&str] = &[
    "__pycache__/",
    "*.py[cod]",
    ".pytest_cache/",
    ".mypy_cache/",
    ".ruff_cache/",
    ".tox/",
    "node_modules/",
    ".next/",
    ".turbo/",
    ".expo/",
    ".parcel-cache/",
    ".eslintcache",
    ".gradle/",
    ".DS_Store",
    "Thumbs.db",
    "*.swp",
];

/// Folder names skipped by the folder walk (projects without Git).
pub const GENERATED_DIRS: &[&str] = &[
    "__pycache__",
    ".pytest_cache",
    ".mypy_cache",
    ".ruff_cache",
    ".tox",
    "node_modules",
    ".next",
    ".turbo",
    ".expo",
    ".parcel-cache",
    ".gradle",
];

/// Whether a file name (not a folder) is generated litter, for the folder walk.
pub fn is_generated_file(name: &str) -> bool {
    matches!(name, ".DS_Store" | "Thumbs.db" | ".eslintcache")
        || name.ends_with(".pyc")
        || name.ends_with(".pyo")
        || name.ends_with(".pyd")
        || name.ends_with(".swp")
}

/// `--exclude=<pattern>` for every pattern, for `git ls-files --others`.
pub fn exclude_args() -> Vec<String> {
    GENERATED_PATTERNS
        .iter()
        .map(|p| format!("--exclude={p}"))
        .collect()
}

/// The `.gitignore` a project AAOP creates starts with.
pub fn starter_gitignore() -> String {
    let mut out = String::from(
        "# Caches and files tools generate (added by AAOP when it created the project)\n",
    );
    for p in GENERATED_PATTERNS {
        out.push_str(p);
        out.push('\n');
    }
    out.push_str("\n# Secrets\n.env\n.env.*\n!.env.example\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_patterns() {
        assert!(is_generated_file("x.pyc") && is_generated_file(".DS_Store"));
        assert!(!is_generated_file("main.py"));
        assert!(exclude_args().contains(&"--exclude=__pycache__/".to_owned()));
        let ignore = starter_gitignore();
        assert!(ignore.contains("node_modules/\n") && ignore.contains("!.env.example"));
        assert!(
            !ignore.contains("dist/"),
            "build outputs stay the project's choice"
        );
    }
}
