// Prevents an additional console window on Windows in release. Do not remove.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // The same binary is the permission-bridge helper Claude Code starts (ADR-018): it serves
    // MCP on stdio and never opens a window.
    let args: Vec<String> = std::env::args().collect();
    // The observer hook helper (ADR-019): forwards one hook event and always exits 0.
    if args
        .iter()
        .any(|a| a == aaop_desktop_lib::providers::claude_code::hook_helper::HELPER_FLAG)
    {
        std::process::exit(
            aaop_desktop_lib::providers::claude_code::hook_helper::main_from_args(&args),
        );
    }
    if args
        .iter()
        .any(|a| a == aaop_desktop_lib::providers::claude_code::permission_mcp::HELPER_FLAG)
    {
        std::process::exit(
            aaop_desktop_lib::providers::claude_code::permission_mcp::main_from_args(&args),
        );
    }
    aaop_desktop_lib::run()
}
