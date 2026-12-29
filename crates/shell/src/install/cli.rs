//! Optional local notifications. Only the event type crosses into the running bar.
use super::{claude_settings, exe, folder, tr, write_atomic, Call};
use serde_json::{json, Value};
use std::path::PathBuf;
fn events(codex: bool) -> impl Iterator<Item = (&'static str, &'static str)> {
    [("PermissionRequest", "approval"), ("Stop", "done")].into_iter().chain((!codex).then_some(("Notification", "idle")))
}

pub fn event(client: &str, kind: &str) -> Option<Call> {
    Some(match (client, kind) {
        ("codex", "done") => Call::CodexDone,
        ("codex", "approval") => Call::CodexApproval,
        ("claude", "idle") => Call::ClaudeIdle,
        ("claude", "done") => Call::ClaudeDone,
        ("claude", "approval") => Call::ClaudeApproval,
        _ => return None,
    })
}
fn path(codex: bool) -> PathBuf {
    if codex {
        std::env::var_os("CODEX_HOME").map(PathBuf::from).unwrap_or_else(|| folder("USERPROFILE", ".codex")).join("hooks.json")
    } else {
        claude_settings()
    }
}
fn group(codex: bool, kind: &str) -> Option<Value> {
    let program = exe();
    if !program.is_absolute() {
        return None;
    }
    let path = program.to_str()?.replace('\\', "/");
    if path.contains(['$', '%', '\u{60}', '\n', '\r', '!']) {
        return None;
    }
    let hook = if codex { json!({"type":"command","command":format!(r#""{path}" --cli-event codex {kind}"#)}) } else { json!({"type":"command","command":path,"args":["--cli-event","claude",kind]}) };
    let mut group = json!({"hooks":[hook]});
    if kind == "idle" {
        group["matcher"] = json!("idle_prompt");
    }
    Some(group)
}
fn update(doc: &mut Value, codex: bool, on: bool) -> Option<()> {
    let root = doc.as_object_mut()?;
    if !on && !root.contains_key("hooks") {
        return Some(());
    }
    let mut removed = false;
    let hooks = root.entry("hooks").or_insert(json!({})).as_object_mut()?;
    for (name, kind) in events(codex) {
        if !on && !hooks.contains_key(name) {
            continue;
        }
        let group = group(codex, kind)?;
        let entries = hooks.entry(name).or_insert(json!([])).as_array_mut()?;
        if on {
            if !entries.contains(&group) {
                entries.push(group);
            }
        } else if !entries.contains(&group) {
            continue;
        } else {
            removed = true;
            entries.retain(|entry| entry != &group);
        }
        if entries.is_empty() {
            hooks.remove(name);
        }
    }
    if hooks.is_empty() && !on && removed {
        root.remove("hooks");
    }
    Some(())
}
pub fn ready(codex: bool) -> bool {
    let Ok(data) = std::fs::read(path(codex)) else { return false };
    let Ok(doc) = serde_json::from_slice::<Value>(data.strip_prefix(&[239, 187, 191]).unwrap_or(&data)) else { return false };
    events(codex).all(|(name, kind)| group(codex, kind).is_some_and(|group| doc["hooks"][name].as_array().is_some_and(|entries| entries.contains(&group))))
}
pub fn set(codex: bool, on: bool) -> Result<(), String> {
    write_hooks(path(codex), codex, on)
}
fn write_hooks(file: PathBuf, codex: bool, on: bool) -> Result<(), String> {
    let read = || match std::fs::read(&file) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.to_string()),
    };
    let bytes = read()?;
    if !on && bytes.is_none() {
        return Ok(());
    }
    let invalid = || tr("This file cannot be read").to_string();
    let mut doc = match &bytes {
        Some(b) => serde_json::from_slice::<Value>(b.strip_prefix(&[239, 187, 191]).unwrap_or(b)).map_err(|_| invalid())?,
        None => json!({}),
    };
    let old = doc.clone();
    update(&mut doc, codex, on).ok_or_else(invalid)?;
    if old == doc {
        return Ok(());
    }
    if let Some(dir) = file.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    if read()? != bytes {
        return Err(invalid());
    }
    write_atomic(&file, serde_json::to_string_pretty(&doc).map_err(|_| invalid())?.as_bytes()).map_err(|e| e.to_string())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hook_files_round_trip() {
        let dir = std::env::temp_dir().join(format!("smooth-hooks-{:?}", windows::core::GUID::new().unwrap()));
        std::fs::create_dir(&dir).unwrap();
        let file = dir.join("settings.json");
        for codex in [true, false] {
            std::fs::write(&file, b"{invalid").unwrap();
            assert!(write_hooks(file.clone(), codex, true).is_err());
            assert_eq!(std::fs::read(&file).unwrap(), b"{invalid");
            std::fs::write(&file, b"{}").unwrap();
            write_hooks(file.clone(), codex, true).unwrap();
            let doc: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
            for (name, kind) in events(codex) {
                assert_eq!(doc["hooks"][name][0], group(codex, kind).unwrap());
            }
            write_hooks(file.clone(), codex, false).unwrap();
            assert_eq!(std::fs::read(&file).unwrap(), b"{}");
        }
        std::fs::remove_file(file).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn keeps_other_hooks() {
        let old = json!({"statusLine":{"command":"other"},"hooks":{"Stop":[{"hooks":[{"command":"existing"}]}]}});
        for codex in [true, false] {
            let mut d = old.clone();
            update(&mut d, codex, true).unwrap();
            update(&mut d, codex, true).unwrap();
            assert_eq!(d["hooks"]["Stop"].as_array().unwrap().len(), 2);
            update(&mut d, codex, false).unwrap();
            assert_eq!(d, old);
        }
        assert!(update(&mut json!({"hooks":false}), true, true).is_none());
        assert!(event("codex", "anything").is_none());
    }
}
