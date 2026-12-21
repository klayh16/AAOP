use serde::Serialize;

/// Stable error envelope returned to the frontend (TDS §14.7).
#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ApiError {
    pub code: String,
    pub message: String,
    pub retryable: bool,
}

#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct RuntimeStatus {
    pub schema_version: u32,
    pub app_version: String,
    pub milestone: String,
}

pub fn runtime_status() -> RuntimeStatus {
    RuntimeStatus {
        schema_version: 1,
        app_version: env!("CARGO_PKG_VERSION").to_owned(),
        milestone: "M0".to_owned(),
    }
}

/// `app_get_runtime_status()` (TDS §14.6).
#[tauri::command]
pub fn app_get_runtime_status() -> Result<RuntimeStatus, ApiError> {
    Ok(runtime_status())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn runtime_status_reports_package_version() {
        let status = runtime_status();
        assert_eq!(status.schema_version, 1);
        assert_eq!(status.app_version, env!("CARGO_PKG_VERSION"));
    }

    #[test]
    fn runtime_status_serializes_camel_case() {
        let json = serde_json::to_value(runtime_status()).expect("serializable");
        assert!(json.get("appVersion").is_some());
        assert!(json.get("schemaVersion").is_some());
    }
}
