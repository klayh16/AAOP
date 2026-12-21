//! AAOP desktop runtime.
//!
//! Milestone 0 only exposes a runtime status command. Provider, process and
//! persistence modules arrive in later milestones (see TECHNICAL_DESIGN_SOLUTION.md §19).

mod commands;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .invoke_handler(tauri::generate_handler![commands::app_get_runtime_status])
        .run(tauri::generate_context!())
        .expect("error while running AAOP");
}
