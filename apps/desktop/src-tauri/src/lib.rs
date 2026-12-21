//! AAOP desktop runtime.
//!
//! Milestone 1: domain model, state machines and the SQLite system of record. Providers,
//! processes and recovery arrive in later milestones (TECHNICAL_DESIGN_SOLUTION.md §19).

pub mod application;
mod commands;
pub mod domain;
pub mod error;
pub mod infrastructure;

use tauri::Manager;

use infrastructure::database::{self, Db};

const DATABASE_FILE: &str = "aaop.db";

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .setup(|app| {
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            let mut conn = database::open(&data_dir.join(DATABASE_FILE))?;
            if application::seed::enabled() {
                let created = application::seed::seed_if_empty(&mut conn)?;
                eprintln!("AAOP_DEV_SEED: created {created} demo tasks");
            }
            app.manage(Db::new(conn));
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
        ])
        .run(tauri::generate_context!())
        .expect("error while running AAOP");
}
