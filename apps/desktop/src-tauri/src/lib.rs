//! AAOP desktop runtime.
//!
//! Milestone 2: managed Claude Code sessions launched detached, log tailing with persisted
//! offsets, interrupt by process group, and re-attach after a restart
//! (TECHNICAL_DESIGN_SOLUTION.md §19).

pub mod application;
mod commands;
pub mod domain;
pub mod error;
pub mod infrastructure;
pub mod providers;

use std::sync::Arc;

use serde::Serialize;
use tauri::{AppHandle, Emitter, Manager};

use application::sessions::{EventSink, Supervisor};
use domain::entities::AgentEvent;
use domain::session::AgentSession;
use domain::task::Task;
use infrastructure::database::{self, Db};

const DATABASE_FILE: &str = "aaop.db";

/// Frontend topics (TDS §8.6). Payloads carry a schema version.
pub const TOPIC_SESSION_UPDATED: &str = "aaop://session-updated";
pub const TOPIC_AGENT_EVENT: &str = "aaop://agent-event";
pub const TOPIC_TASK_UPDATED: &str = "aaop://task-updated";

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct TaskUpdated<'a> {
    schema_version: u32,
    task: &'a Task,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionUpdated<'a> {
    schema_version: u32,
    session: &'a AgentSession,
}

struct TauriSink(AppHandle);

impl EventSink for TauriSink {
    fn session_updated(&self, session: &AgentSession) {
        let _ = self.0.emit(
            TOPIC_SESSION_UPDATED,
            SessionUpdated {
                schema_version: 1,
                session,
            },
        );
    }

    fn agent_event(&self, event: &AgentEvent) {
        let _ = self.0.emit(TOPIC_AGENT_EVENT, event);
    }

    fn task_updated(&self, task: &Task) {
        let _ = self.0.emit(
            TOPIC_TASK_UPDATED,
            TaskUpdated {
                schema_version: 1,
                task,
            },
        );
    }
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let mut conn = database::open(&data_dir.join(DATABASE_FILE))?;
            if application::seed::enabled() {
                let created = application::seed::seed_if_empty(&mut conn)?;
                eprintln!("AAOP_DEV_SEED: created {created} demo tasks");
            }
            let db = Db::new(conn);
            let supervisor = Supervisor::new(
                db.clone(),
                Arc::new(TauriSink(app.handle().clone())),
                &data_dir,
            );
            app.manage(db.clone());
            app.manage(Arc::clone(&supervisor));

            // Startup work runs in the background so the window is usable at once (TDS §16).
            std::thread::spawn(move || {
                if let Err(e) = supervisor.recover() {
                    eprintln!("AAOP recovery failed: {e}");
                }
                let detected = db.with(|conn| {
                    application::providers::detect(
                        conn,
                        &providers::claude_code::ClaudeCodeAdapter,
                        None,
                    )
                });
                if let Err(e) = detected {
                    eprintln!("AAOP provider detection failed: {e}");
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::app::app_get_runtime_status,
            commands::projects::project_add,
            commands::projects::project_list,
            commands::projects::project_get,
            commands::tasks::task_create,
            commands::tasks::task_list,
            commands::tasks::task_get,
            commands::tasks::task_get_events,
            commands::tasks::task_get_diff,
            commands::tasks::task_get_setup_log,
            commands::tasks::task_remove_worktree,
            commands::projects::project_get_worktree_setup,
            commands::projects::project_set_worktree_setup,
            commands::sessions::session_get_logs,
            commands::sessions::dashboard_get_summary,
            commands::sessions::events_list,
            commands::providers::provider_detect_installations,
            commands::providers::provider_list_installations,
            commands::sessions::session_launch,
            commands::sessions::session_interrupt,
            commands::sessions::session_list,
            commands::sessions::session_get,
            commands::sessions::session_get_events,
        ])
        .run(tauri::generate_context!())
        .expect("error while running AAOP");
}
