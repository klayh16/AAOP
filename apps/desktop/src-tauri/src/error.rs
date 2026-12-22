//! Error types and the stable envelope sent to the frontend (TDS §14.7).

use serde::Serialize;

use crate::domain::session::SessionTransitionError;
use crate::domain::task::TaskTransitionError;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("{entity} {id} was not found")]
    NotFound { entity: &'static str, id: String },
    #[error("{0}")]
    InvalidInput(String),
    #[error("{0}")]
    ProjectPathInvalid(String),
    #[error("{0}")]
    AlreadyExists(String),
    #[error(transparent)]
    TaskTransition(#[from] TaskTransitionError),
    #[error(transparent)]
    SessionTransition(#[from] SessionTransitionError),
    #[error("the task has used all {max} launch attempts")]
    AttemptBudgetExhausted { max: i64 },
    #[error("log offset for session {session_id} would move backwards")]
    OffsetRegression { session_id: String },
    #[error("{0}")]
    Process(String),
    #[error("{0}")]
    ProviderUnavailable(String),
    #[error("{0}")]
    ProjectBusy(String),
    #[error("{0}")]
    SetupFailed(String),
    #[error("{0}")]
    WorktreeDirty(String),
    #[error("{0}")]
    Git(String),
    /// Optimistic concurrency: the record changed since the caller read it.
    #[error("{0}")]
    Conflict(String),
    #[error("database error: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("database migration failed: {0}")]
    Migration(String),
    #[error("{0}")]
    Internal(String),
}

impl AppError {
    pub fn code(&self) -> &'static str {
        match self {
            Self::NotFound { .. } => "not_found",
            Self::InvalidInput(_) => "invalid_input",
            Self::ProjectPathInvalid(_) => "project_path_invalid",
            Self::AlreadyExists(_) => "already_exists",
            Self::TaskTransition(_) | Self::SessionTransition(_) => "invalid_transition",
            Self::AttemptBudgetExhausted { .. } => "attempt_budget_exhausted",
            Self::OffsetRegression { .. } => "offset_regression",
            Self::Process(_) => "process_error",
            Self::ProviderUnavailable(_) => "provider_unavailable",
            Self::ProjectBusy(_) => "project_busy",
            Self::SetupFailed(_) => "worktree_setup_failed",
            Self::WorktreeDirty(_) => "worktree_dirty",
            Self::Git(_) => "git_error",
            Self::Conflict(_) => "conflict",
            Self::Database(_) => "database_error",
            Self::Migration(_) => "migration_failed",
            Self::Internal(_) => "internal_error",
        }
    }

    fn retryable(&self) -> bool {
        matches!(
            self,
            Self::Database(rusqlite::Error::SqliteFailure(e, _))
                if matches!(e.code, rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)
        )
    }

    pub fn not_found(entity: &'static str, id: impl Into<String>) -> Self {
        Self::NotFound {
            entity,
            id: id.into(),
        }
    }
}

pub type AppResult<T> = Result<T, AppError>;

/// Stable error envelope returned to the frontend (TDS §14.7).
#[derive(Debug, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ApiError {
    pub code: String,
    pub message: String,
    pub retryable: bool,
}

impl From<AppError> for ApiError {
    fn from(error: AppError) -> Self {
        // Database messages can echo SQL fragments; keep them out of the UI.
        let message = match &error {
            AppError::Database(_) => "A database operation failed.".to_owned(),
            other => other.to_string(),
        };
        Self {
            code: error.code().to_owned(),
            message,
            retryable: error.retryable(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn api_error_uses_stable_codes_and_hides_sql() {
        let api: ApiError = AppError::not_found("task", "t1").into();
        assert_eq!(api.code, "not_found");
        assert_eq!(api.message, "task t1 was not found");

        let db = AppError::Database(rusqlite::Error::InvalidQuery);
        let api: ApiError = db.into();
        assert_eq!(api.code, "database_error");
        assert_eq!(api.message, "A database operation failed.");
        assert!(!api.retryable);
    }
}
