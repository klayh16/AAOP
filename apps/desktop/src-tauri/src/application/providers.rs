//! Provider detection (TDS §5.4, §14.1).

use std::path::Path;

use rusqlite::Connection;

use crate::domain::entities::ProviderInstallation;
use crate::error::{AppError, AppResult};
use crate::infrastructure::database::providers;
use crate::providers::{ProviderAdapter, claude_code};

/// Probes the known install locations (and an optional user-chosen path) and stores what it
/// finds. Probing runs the executable's `--version`/`--help` only.
pub fn detect(
    conn: &Connection,
    adapter: &dyn ProviderAdapter,
    extra_path: Option<&str>,
) -> AppResult<Vec<ProviderInstallation>> {
    let mut paths = claude_code::candidate_paths();
    if let Some(extra) = extra_path.map(str::trim).filter(|p| !p.is_empty()) {
        let path = Path::new(extra);
        if !path.is_absolute() {
            return Err(AppError::InvalidInput(format!(
                "{extra} is not an absolute path"
            )));
        }
        paths.insert(0, path.to_path_buf());
    }
    for path in paths {
        let probe = adapter.probe(&path);
        let capabilities = serde_json::to_value(&probe)
            .map_err(|e| AppError::Internal(format!("serialize probe: {e}")))?;
        providers::upsert(
            conn,
            adapter.provider(),
            &path.to_string_lossy(),
            probe.version.as_deref(),
            probe.availability,
            &capabilities,
        )?;
    }
    providers::list(conn)
}
