//! Tauri commands (TDS §14). Each returns `Result<T, ApiError>`, the typed equivalent of the
//! §14.7 envelope: the frontend receives `data` on success or a rejected `ApiError`.

pub mod app;
pub mod approvals;
pub mod observation;
pub mod plans;
pub mod projects;
pub mod providers;
pub mod recovery;
pub mod sessions;
pub mod tasks;
pub mod verification;
