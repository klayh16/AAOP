use serde::Serialize;
use tauri::State;

use crate::error::ApiError;
use crate::infrastructure::database::{self, Db};

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeStatus {
    /// Version of this DTO.
    pub schema_version: u32,
    pub app_version: String,
    pub milestone: String,
    pub database_schema_version: i64,
}

pub fn runtime_status(database_schema_version: i64) -> RuntimeStatus {
    RuntimeStatus {
        schema_version: 1,
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
        milestone: "M2".to_owned(),
        database_schema_version,
    }
}

/// `app_get_runtime_status()` (TDS §14.6).
#[tauri::command]
pub async fn app_get_runtime_status(db: State<'_, Db>) -> Result<RuntimeStatus, ApiError> {
    let version = db.call(|conn| database::schema_version(conn)).await?;
    Ok(runtime_status(version))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_status_reports_package_version() {
        let status = runtime_status(1);
        assert_eq!(status.schema_version, 1);
        assert_eq!(status.app_version, env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn runtime_status_serializes_camel_case() {
        let json = serde_json::to_value(runtime_status(1)).expect("serializable");
        assert!(json.get("appVersion").is_some());
        assert!(json.get("schemaVersion").is_some());
        assert_eq!(
            json.get("databaseSchemaVersion"),
            Some(&serde_json::json!(1))
        );
    }
}

/// Set once the user has agreed to quit while agents are running.
pub struct QuitConfirmed(pub std::sync::atomic::AtomicBool);

/// Agents AAOP launched that are still running; quitting now denies their approvals.
pub fn running_agents(db: &Db) -> usize {
    db.with(|conn| crate::infrastructure::database::sessions::list_active_managed(conn))
        .map(|s| s.len())
        .unwrap_or(0)
}

/// Quits after the user confirmed it in the window (TDS §16).
#[tauri::command]
pub fn app_quit(app: tauri::AppHandle, confirmed: State<'_, QuitConfirmed>) {
    confirmed.0.store(true, std::sync::atomic::Ordering::SeqCst);
    app.exit(0);
}
