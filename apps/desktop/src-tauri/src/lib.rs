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
use tauri::{AppHandle, Emitter, Manager, RunEvent, WindowEvent};
use tauri_plugin_notification::NotificationExt;

use application::approvals::ApprovalService;
use application::sessions::{BridgeSettings, EventSink, Supervisor};
use domain::entities::{AgentEvent, Approval};
use domain::session::AgentSession;
use domain::task::Task;
use infrastructure::database::{self, Db};
use infrastructure::ipc::IpcServer;

const DATABASE_FILE: &str = "aaop.db";

/// Frontend topics (TDS §8.6). Payloads carry a schema version.
pub const TOPIC_SESSION_UPDATED: &str = "aaop://session-updated";
pub const TOPIC_AGENT_EVENT: &str = "aaop://agent-event";
pub const TOPIC_TASK_UPDATED: &str = "aaop://task-updated";
pub const TOPIC_APPROVAL_UPDATED: &str = "aaop://approval-updated";
pub const TOPIC_VERIFICATION_UPDATED: &str = "aaop://verification-updated";
pub const TOPIC_PLAN_UPDATED: &str = "aaop://plan-updated";

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct PlanUpdated<'a> {
    schema_version: u32,
    plan_id: &'a str,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct VerificationUpdated<'a> {
    schema_version: u32,
    task_id: &'a str,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ApprovalUpdated<'a> {
    schema_version: u32,
    approval: &'a Approval,
}

/// Keeps the IPC listener alive for the life of the app.
struct IpcState(#[allow(dead_code)] std::sync::Mutex<Option<IpcServer>>);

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

    fn approval_updated(&self, approval: &Approval, new_request: bool) {
        let _ = self.0.emit(
            TOPIC_APPROVAL_UPDATED,
            ApprovalUpdated {
                schema_version: 1,
                approval,
            },
        );
        if new_request {
            // The tool name only: the input may hold paths or secrets (TDS §15.4).
            let tool = approval.tool_name.as_deref().unwrap_or("A tool");
            let _ = self
                .0
                .notification()
                .builder()
                .title("AAOP: approval needed")
                .body(format!("{tool} is waiting for your decision."))
                .show();
        }
    }

    fn approval_reminder(&self, approval: &Approval) {
        // The tool name only: the input may hold paths or secrets (TDS §15.4).
        let tool = approval.tool_name.as_deref().unwrap_or("A tool");
        let _ = self
            .0
            .notification()
            .builder()
            .title("AAOP: approval still waiting")
            .body(format!(
                "{tool} is denied in about 2 minutes unless you answer."
            ))
            .show();
    }

    fn plan_updated(&self, plan_id: &str) {
        let _ = self.0.emit(
            TOPIC_PLAN_UPDATED,
            PlanUpdated {
                schema_version: 1,
                plan_id,
            },
        );
    }

    fn verification_updated(&self, task_id: &str) {
        let _ = self.0.emit(
            TOPIC_VERIFICATION_UPDATED,
            VerificationUpdated {
                schema_version: 1,
                task_id,
            },
        );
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
        .plugin(tauri_plugin_notification::init())
        .setup(|app| {
            // Debug builds can run against a separate folder (tests, demos) so they never touch
            // the data of an AAOP that is already open. Release builds ignore this.
            let data_dir = match std::env::var_os("AAOP_DATA_DIR") {
                Some(dir) if cfg!(debug_assertions) => std::path::PathBuf::from(dir),
                _ => app.path().app_data_dir()?,
            };
            std::fs::create_dir_all(&data_dir)?;
            let mut conn = database::open(&data_dir.join(DATABASE_FILE))?;
            if application::seed::enabled() {
                let created = application::seed::seed_if_empty(&mut conn)?;
                eprintln!("AAOP_DEV_SEED: created {created} demo tasks");
            }
            let db = Db::new(conn);
            let sink: Arc<dyn EventSink> = Arc::new(TauriSink(app.handle().clone()));

            // Permission bridge (ADR-014/016/018): approvals over a private socket. If the
            // socket cannot be opened, sessions fall back to static permissions.
            let approvals = ApprovalService::new(db.clone(), Arc::clone(&sink));
            let socket = data_dir.join("ipc").join("aaop.sock");
            // The executable Claude Code runs as the hook helper: the app binary itself (ADR-019).
            let executable = std::env::current_exe()
                .and_then(std::fs::canonicalize)
                .unwrap_or_else(|_| std::path::PathBuf::from("aaop-desktop"));
            let observer = application::observation::ObservationService::new(
                db.clone(),
                Arc::clone(&sink),
                socket.clone(),
                executable,
            );
            app.manage(Arc::clone(&observer));
            let server = infrastructure::ipc::serve_with(
                &socket,
                Arc::clone(&approvals) as _,
                Some(Arc::clone(&observer) as _),
            );
            let bridge = match (&server, std::env::current_exe()) {
                (Ok(_), Ok(exe)) => Some(BridgeSettings {
                    socket,
                    helper_executable: exe,
                }),
                (Err(e), _) => {
                    eprintln!("AAOP permission bridge disabled: {e}");
                    None
                }
                (_, Err(e)) => {
                    eprintln!("AAOP permission bridge disabled: {e}");
                    None
                }
            };
            let supervisor = match bridge {
                Some(bridge) => {
                    Supervisor::with_bridge(db.clone(), Arc::clone(&sink), &data_dir, bridge)
                }
                None => Supervisor::new(db.clone(), Arc::clone(&sink), &data_dir),
            };
            app.manage(IpcState(std::sync::Mutex::new(server.ok())));
            app.manage(commands::app::QuitConfirmed(
                std::sync::atomic::AtomicBool::new(false),
            ));
            app.manage(db.clone());
            app.manage(Arc::clone(&supervisor));
            app.manage(Arc::clone(&approvals));
            let verifier = application::verification::VerificationService::new(
                db.clone(),
                Arc::clone(&sink),
                &data_dir,
            );
            supervisor.set_verifier(Arc::clone(&verifier));
            app.manage(Arc::clone(&verifier));
            let plan_service = application::plans::PlanService::new(
                db.clone(),
                Arc::clone(&supervisor),
                Arc::clone(&sink),
                &data_dir,
            );
            plan_service.set_verifier(Arc::clone(&verifier));
            app.manage(Arc::clone(&plan_service));

            // Requests nobody answered in time are expired (the helper has already denied).
            // Observed sessions silent mid-turn become unknown (TDS §6.2).
            let sweeper = Arc::clone(&approvals);
            let silence = Arc::clone(&observer);
            let stalls = Arc::clone(&supervisor);
            let orchestrator = Arc::clone(&plan_service);
            std::thread::spawn(move || {
                // Once: steps merged before ADR-030 get their branch moved to what was merged.
                match orchestrator.adopt_merged_snapshots() {
                    Ok(n) if n > 0 => {
                        eprintln!("AAOP moved {n} merged step branch(es) to their snapshot")
                    }
                    Ok(_) => {}
                    Err(e) => eprintln!("AAOP merged-step check failed: {e}"),
                }
                loop {
                    if let Err(e) = sweeper.expire_due() {
                        eprintln!("AAOP approval sweep failed: {e}");
                    }
                    if let Err(e) = sweeper.remind_due() {
                        eprintln!("AAOP approval reminder failed: {e}");
                    }
                    if let Err(e) = silence.mark_silent() {
                        eprintln!("AAOP observed-session sweep failed: {e}");
                    }
                    if let Err(e) = stalls.sweep_stalls() {
                        eprintln!("AAOP stall sweep failed: {e}");
                    }
                    // Plans carry on from what the database says (ADR-022).
                    if let Err(e) = orchestrator.reconcile_all() {
                        eprintln!("AAOP plan orchestration failed: {e}");
                    }
                    std::thread::sleep(std::time::Duration::from_secs(5));
                }
            });

            // Startup work runs in the background so the window is usable at once (TDS §16).
            std::thread::spawn(move || {
                if let Err(e) = verifier.recover() {
                    eprintln!("AAOP verification recovery failed: {e}");
                }
                if let Err(e) = supervisor.recover() {
                    eprintln!("AAOP recovery failed: {e}");
                }
                let detected = application::providers::detect_all(&db, None, None);
                if let Err(e) = detected {
                    eprintln!("AAOP provider detection failed: {e}");
                }
            });
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::app::app_get_runtime_status,
            commands::app::app_quit,
            commands::projects::project_add,
            commands::projects::project_create,
            commands::projects::project_list,
            commands::projects::project_set_pinned,
            commands::projects::project_worktree_report,
            commands::projects::project_remove_worktrees,
            commands::projects::project_get,
            commands::tasks::task_create,
            commands::tasks::task_preview_prompt,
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
            commands::approvals::approval_list,
            commands::approvals::approval_page,
            commands::approvals::approval_rules_list,
            commands::approvals::approval_rule_add,
            commands::approvals::approval_rule_delete,
            commands::approvals::project_approval_auto,
            commands::approvals::project_set_approval_auto,
            commands::approvals::project_agent_guidance,
            commands::approvals::project_set_agent_guidance,
            commands::approvals::project_sandbox,
            commands::approvals::project_set_sandbox,
            commands::approvals::approval_rule_test,
            commands::approvals::approval_rule_preview,
            commands::approvals::approval_rule_insights,
            commands::approvals::approval_decide,
            commands::recovery::checkpoint_list,
            commands::recovery::checkpoint_save,
            commands::recovery::task_dismiss_stall,
            commands::recovery::task_mark_stalled,
            commands::recovery::task_mark_failed_after_check,
            commands::recovery::task_set_stall_after,
            commands::recovery::task_follow_up,
            commands::recovery::task_finish,
            commands::plans::plan_list,
            commands::plans::plan_get,
            commands::plans::plan_create,
            commands::plans::plan_start_drafting,
            commands::plans::plan_save_steps,
            commands::plans::plan_discuss,
            commands::plans::plan_approve,
            commands::plans::plan_merge_step,
            commands::plans::plan_resolve_conflict,
            commands::plans::plan_skip_step,
            commands::plans::plan_fix_step,
            commands::plans::plan_recheck_milestone,
            commands::plans::plan_approve_milestone,
            commands::plans::plan_set_paused,
            commands::plans::plan_cancel,
            commands::plans::plan_request_changes,
            commands::plans::plan_set_checklist_done,
            commands::plans::plan_start_clarify,
            commands::plans::plan_answer_questions,
            commands::plans::plan_skip_clarify,
            commands::plans::plan_save_requirements,
            commands::plans::plan_reopen,
            commands::plans::plan_discard_reopen,
            commands::plans::plan_update_settings,
            commands::observation::observation_status,
            commands::observation::observation_preview,
            commands::observation::observation_apply,
            commands::observation::observation_diagnostics,
            commands::verification::project_list_verification_commands,
            commands::verification::project_save_verification_command,
            commands::verification::project_delete_verification_command,
            commands::verification::task_run_verification,
            commands::verification::task_cancel_verification,
            commands::verification::task_get_verification,
            commands::verification::task_accept_manual,
            commands::verification::verification_get_log,
            commands::providers::provider_detect_installations,
            commands::providers::provider_list_installations,
            commands::sessions::session_launch,
            commands::sessions::session_interrupt,
            commands::sessions::session_list,
            commands::sessions::session_get,
            commands::sessions::session_get_events,
            commands::sessions::session_events_page,
        ])
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event
                && quit_needs_confirming(window.app_handle())
            {
                api.prevent_close();
            }
        })
        .build(tauri::generate_context!())
        .expect("error while building AAOP")
        .run(|app, event| {
            if let RunEvent::ExitRequested { api, .. } = event
                && quit_needs_confirming(app)
            {
                api.prevent_exit();
            }
        });
}

/// Topic asking the window to confirm quitting while agents run; payload: how many.
const TOPIC_QUIT_REQUESTED: &str = "app://quit-requested";

/// While AAOP is closed every request that needs approval is denied, so quitting with agents
/// running asks first (once the user confirms, `app_quit` exits).
fn quit_needs_confirming(app: &AppHandle) -> bool {
    let confirmed = app
        .try_state::<commands::app::QuitConfirmed>()
        .is_some_and(|c| c.0.load(std::sync::atomic::Ordering::SeqCst));
    if confirmed {
        return false;
    }
    let Some(db) = app.try_state::<Db>() else {
        return false;
    };
    let running = commands::app::running_agents(&db);
    if running == 0 {
        return false;
    }
    let _ = app.emit(TOPIC_QUIT_REQUESTED, running);
    true
}
