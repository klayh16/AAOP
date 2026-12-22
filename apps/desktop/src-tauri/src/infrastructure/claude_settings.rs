//! Claude Code project-local settings (`.claude/settings.local.json`) for observer hooks
//! (TDS §7.5). AAOP only adds and removes its own hook entries, recognised by the first argument
//! `--aaop-hook`; every other key and hook is kept as it is, in its order.

use std::path::{Path, PathBuf};

use serde::Serialize;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use crate::error::{AppError, AppResult};
use crate::providers::claude_code::hook_helper::HELPER_FLAG;

pub const SETTINGS_RELATIVE: &str = ".claude/settings.local.json";
pub const EXCLUDE_LINE: &str = ".claude/settings.local.json";
/// Seconds; the helper itself gives up after about one.
pub const HOOK_TIMEOUT_SECONDS: u64 = 5;

/// Hook events AAOP observes, and whether the event takes a matcher.
pub const EVENTS: [(&str, bool); 9] = [
    ("SessionStart", true),
    ("UserPromptSubmit", false),
    ("PreToolUse", true),
    ("PostToolUse", true),
    ("PostToolUseFailure", true),
    ("Notification", true),
    ("SubagentStop", true),
    ("Stop", false),
    ("SessionEnd", false),
];

/// The exact hook handler AAOP installs: exec form (no shell), async, short timeout.
pub fn handler(executable: &str, args: &[String]) -> Value {
    json!({
        "type": "command",
        "command": executable,
        "args": args,
        "async": true,
        "timeout": HOOK_TIMEOUT_SECONDS,
    })
}

fn is_ours(hook: &Value) -> bool {
    hook.get("args")
        .and_then(Value::as_array)
        .and_then(|a| a.first())
        .and_then(Value::as_str)
        == Some(HELPER_FLAG)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallState {
    NotInstalled,
    Installed,
    /// Some AAOP entries exist but differ from what this app would write (missing events,
    /// an old app path or socket).
    NeedsRepair,
}

/// AAOP's handlers per event, in file order.
fn our_handlers(settings: &Value) -> Vec<(String, Value)> {
    let mut out = Vec::new();
    if let Some(hooks) = settings.get("hooks").and_then(Value::as_object) {
        for (event, groups) in hooks {
            for group in groups.as_array().into_iter().flatten() {
                for hook in group
                    .get("hooks")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                {
                    if is_ours(hook) {
                        out.push((event.clone(), hook.clone()));
                    }
                }
            }
        }
    }
    out
}

pub fn state(settings: &Value, expected: &Value) -> InstallState {
    let ours = our_handlers(settings);
    if ours.is_empty() {
        return InstallState::NotInstalled;
    }
    let exact = ours.len() == EVENTS.len()
        && EVENTS
            .iter()
            .all(|(event, _)| ours.iter().any(|(e, h)| e == event && h == expected));
    if exact {
        InstallState::Installed
    } else {
        InstallState::NeedsRepair
    }
}

/// Removes every AAOP handler, then any group or event left empty by that. Returns whether
/// the settings changed.
pub fn remove_ours(settings: &mut Value) -> bool {
    let Some(hooks) = settings.get_mut("hooks").and_then(Value::as_object_mut) else {
        return false;
    };
    let mut changed = false;
    for groups in hooks.values_mut() {
        let Some(list) = groups.as_array_mut() else {
            continue;
        };
        for group in list.iter_mut() {
            if let Some(handlers) = group.get_mut("hooks").and_then(Value::as_array_mut) {
                let before = handlers.len();
                handlers.retain(|h| !is_ours(h));
                if handlers.len() != before {
                    changed = true;
                }
            }
        }
        if changed {
            list.retain(|g| {
                g.get("hooks")
                    .and_then(Value::as_array)
                    .is_none_or(|h| !h.is_empty())
            });
        }
    }
    if changed {
        hooks.retain(|_, groups| groups.as_array().is_none_or(|l| !l.is_empty()));
        if hooks.is_empty()
            && let Some(map) = settings.as_object_mut()
        {
            map.remove("hooks");
        }
    }
    changed
}

/// Installs (or repairs) AAOP's handlers: old AAOP entries are removed first, then one group
/// per event is appended after the user's own groups.
pub fn install(settings: &mut Value, expected: &Value) -> AppResult<()> {
    if !settings.is_object() {
        return Err(AppError::InvalidInput(
            "the settings file is not a JSON object".into(),
        ));
    }
    remove_ours(settings);
    let map = settings
        .as_object_mut()
        .ok_or_else(|| AppError::Internal("not an object".into()))?;
    let hooks = map
        .entry("hooks")
        .or_insert_with(|| Value::Object(Map::new()));
    let Some(hooks) = hooks.as_object_mut() else {
        return Err(AppError::InvalidInput(
            "\"hooks\" in the settings file is not an object".into(),
        ));
    };
    for (event, matcher) in EVENTS {
        let groups = hooks
            .entry(event)
            .or_insert_with(|| Value::Array(Vec::new()));
        let Some(list) = groups.as_array_mut() else {
            return Err(AppError::InvalidInput(format!(
                "\"hooks.{event}\" in the settings file is not a list"
            )));
        };
        let group = if matcher {
            json!({ "matcher": "*", "hooks": [expected] })
        } else {
            json!({ "hooks": [expected] })
        };
        list.push(group);
    }
    Ok(())
}

/// Two-space JSON with a trailing newline, the layout Claude Code writes.
pub fn render(settings: &Value) -> AppResult<String> {
    let mut text =
        serde_json::to_string_pretty(settings).map_err(|e| AppError::Internal(e.to_string()))?;
    text.push('\n');
    Ok(text)
}

pub fn hash(text: Option<&str>) -> String {
    match text {
        Some(t) => crate::infrastructure::fingerprint::hex(&Sha256::digest(t.as_bytes())),
        None => "absent".into(),
    }
}

pub fn path_in(root: &Path) -> PathBuf {
    root.join(SETTINGS_RELATIVE)
}

/// The current file: `None` when it does not exist.
pub fn read(root: &Path) -> AppResult<Option<String>> {
    match std::fs::read_to_string(path_in(root)) {
        Ok(text) => Ok(Some(text)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(AppError::Internal(format!("read {SETTINGS_RELATIVE}: {e}"))),
    }
}

/// Parses the file; an absent or blank file is an empty object.
pub fn parse(text: Option<&str>) -> Result<Value, String> {
    match text.map(str::trim) {
        None | Some("") => Ok(Value::Object(Map::new())),
        Some(t) => match serde_json::from_str::<Value>(t) {
            Ok(v) if v.is_object() => Ok(v),
            Ok(_) => Err("the file is not a JSON object".into()),
            Err(e) => Err(format!("the file is not valid JSON ({e})")),
        },
    }
}

/// Writes atomically (temp file + rename), or removes the file when `text` is `None`.
pub fn write(root: &Path, text: Option<&str>) -> AppResult<()> {
    let path = path_in(root);
    match text {
        None => match std::fs::remove_file(&path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(AppError::Internal(format!(
                "remove {SETTINGS_RELATIVE}: {e}"
            ))),
        },
        Some(text) => {
            let dir = path
                .parent()
                .ok_or_else(|| AppError::Internal("settings path has no folder".into()))?;
            std::fs::create_dir_all(dir)
                .map_err(|e| AppError::Internal(format!("create .claude: {e}")))?;
            let tmp = dir.join(format!(".settings.local.json.aaop-{}", std::process::id()));
            std::fs::write(&tmp, text)
                .map_err(|e| AppError::Internal(format!("write {SETTINGS_RELATIVE}: {e}")))?;
            std::fs::rename(&tmp, &path).map_err(|e| {
                let _ = std::fs::remove_file(&tmp);
                AppError::Internal(format!("replace {SETTINGS_RELATIVE}: {e}"))
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ours() -> Value {
        handler(
            "/Applications/AAOP.app/Contents/MacOS/aaop-desktop",
            &[HELPER_FLAG.into(), "--socket".into(), "/x/aaop.sock".into()],
        )
    }

    fn user_settings() -> Value {
        serde_json::from_str(
            r#"{
              "permissions": { "allow": ["Bash(npm test)"] },
              "model": "opus",
              "hooks": {
                "PreToolUse": [
                  { "matcher": "Bash", "hooks": [{ "type": "command", "command": "./lint.sh" }] }
                ],
                "Stop": [ { "hooks": [{ "type": "command", "command": "say done" }] } ]
              }
            }"#,
        )
        .expect("json")
    }

    #[test]
    fn install_keeps_everything_else_and_uninstall_restores_it_exactly() {
        let original = user_settings();
        let mut s = original.clone();
        install(&mut s, &ours()).expect("install");
        assert_eq!(state(&s, &ours()), InstallState::Installed);
        assert_eq!(s["permissions"], original["permissions"]);
        assert_eq!(s["model"], "opus");
        // The user's own group stays first in its event.
        assert_eq!(
            s["hooks"]["PreToolUse"][0],
            original["hooks"]["PreToolUse"][0]
        );
        assert_eq!(s["hooks"]["PreToolUse"][1]["matcher"], "*");
        assert!(
            s["hooks"]["Stop"][1].get("matcher").is_none(),
            "Stop takes no matcher"
        );
        // Key order is kept.
        let keys: Vec<&String> = s.as_object().expect("obj").keys().collect();
        assert_eq!(keys, ["permissions", "model", "hooks"]);

        assert!(remove_ours(&mut s));
        assert_eq!(s, original);
        assert_eq!(
            render(&s).expect("render"),
            render(&original).expect("render")
        );
    }

    #[test]
    fn installing_twice_leaves_one_set_and_old_paths_are_repaired() {
        let mut s = Value::Object(Map::new());
        install(&mut s, &ours()).expect("install");
        install(&mut s, &ours()).expect("again");
        assert_eq!(our_handlers(&s).len(), EVENTS.len());

        let moved = handler(
            "/new/place/aaop-desktop",
            &[HELPER_FLAG.into(), "--socket".into(), "/x/aaop.sock".into()],
        );
        assert_eq!(state(&s, &moved), InstallState::NeedsRepair);
        install(&mut s, &moved).expect("repair");
        assert_eq!(state(&s, &moved), InstallState::Installed);

        assert!(remove_ours(&mut s));
        assert_eq!(s, json!({}), "only AAOP entries were there");
    }

    #[test]
    fn a_missing_event_needs_repair() {
        let mut s = Value::Object(Map::new());
        install(&mut s, &ours()).expect("install");
        s["hooks"]
            .as_object_mut()
            .expect("hooks")
            .remove("SessionEnd");
        assert_eq!(state(&s, &ours()), InstallState::NeedsRepair);
    }

    #[test]
    fn invalid_files_are_refused() {
        assert!(parse(Some("{ not json")).is_err());
        assert!(parse(Some("[1, 2]")).is_err());
        assert_eq!(parse(None).expect("absent"), json!({}));
        assert_eq!(parse(Some("  \n")).expect("blank"), json!({}));
        let mut odd = json!({ "hooks": [] });
        assert!(install(&mut odd, &ours()).is_err());
    }

    #[test]
    fn files_are_written_atomically_and_removed() {
        let dir = tempfile::tempdir().expect("tmp");
        assert_eq!(read(dir.path()).expect("read"), None);
        write(dir.path(), Some("{}\n")).expect("write");
        assert_eq!(read(dir.path()).expect("read").as_deref(), Some("{}\n"));
        write(dir.path(), None).expect("remove");
        assert_eq!(read(dir.path()).expect("read"), None);
        assert_ne!(hash(Some("{}")), hash(None));
    }
}
