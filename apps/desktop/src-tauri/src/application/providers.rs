//! Provider detection (TDS §5.4, §14.1).

use std::path::{Path, PathBuf};

use crate::domain::entities::ProviderInstallation;
use crate::domain::session::Provider;
use crate::error::{AppError, AppResult};
use crate::infrastructure::database::{Db, providers};
use crate::providers::{ProbeResult, ProviderAdapter, adapter_for, all_adapters};

/// Probes the known install locations of every provider (or only `only`), plus an optional
/// user-chosen executable, and stores what it finds. Probes run `--version`/`--help` only and
/// happen outside the database lock (a Node CLI takes a second or two to answer).
pub fn detect_all(
    db: &Db,
    only: Option<Provider>,
    extra_path: Option<&str>,
) -> AppResult<Vec<ProviderInstallation>> {
    let extra = match extra_path.map(str::trim).filter(|p| !p.is_empty()) {
        Some(p) if !Path::new(p).is_absolute() => {
            return Err(AppError::InvalidInput(format!(
                "{p} is not an absolute path"
            )));
        }
        Some(p) => Some(PathBuf::from(p)),
        None => None,
    };
    let adapters: Vec<&'static dyn ProviderAdapter> = match only {
        Some(p) => adapter_for(p).into_iter().collect(),
        None => all_adapters().to_vec(),
    };
    if extra.is_some() && adapters.len() != 1 {
        return Err(AppError::InvalidInput(
            "choose which provider the executable belongs to".into(),
        ));
    }
    let mut found: Vec<(Provider, PathBuf, ProbeResult)> = Vec::new();
    for adapter in adapters {
        let mut paths = adapter.candidate_paths();
        if let Some(p) = &extra {
            paths.insert(0, p.clone());
        }
        for path in paths {
            found.push((adapter.provider(), path.clone(), adapter.probe(&path)));
        }
    }
    db.with(|conn| {
        for (provider, path, probe) in &found {
            let capabilities = serde_json::to_value(probe)
                .map_err(|e| AppError::Internal(format!("serialize probe: {e}")))?;
            providers::upsert(
                conn,
                *provider,
                &path.to_string_lossy(),
                probe.version.as_deref(),
                probe.availability,
                &capabilities,
            )?;
        }
        providers::list(conn)
    })
}
