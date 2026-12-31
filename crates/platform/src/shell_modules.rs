//! Optional Smooth Shell integration. A missing component leaves the native action intact.
use std::path::{Path, PathBuf};
use std::process::Command;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{OpenEventW, SetEvent, EVENT_MODIFY_STATE, SYNCHRONIZATION_SYNCHRONIZE};

fn local() -> Option<PathBuf> {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
}

pub fn manager() -> Option<PathBuf> {
    Some(local()?.join(r"Programs\SmoothShell\SmoothShell.exe")).filter(|p| p.is_file())
}

pub fn file_picker() -> Option<PathBuf> {
    let exe = local()?.join(r"Programs\SmoothShell\SmoothFilePicker.exe");
    (exe.is_file() && enabled("FilePicker", true)).then_some(exe)
}

pub fn visual(pid: u32) -> bool {
    let Some(path) = crate::util::process_path(pid) else { return false };
    let Some(root) = local() else { return false };
    let dir = root.join(r"Programs\SmoothShell");
    ["SmoothShell.exe", "SmoothDesktop.exe", "SmoothTaskView.exe", "SmoothFilePicker.exe"].iter().any(|name| path.eq_ignore_ascii_case(&dir.join(name).to_string_lossy()))
}

pub fn session() -> bool {
    unsafe { OpenEventW(SYNCHRONIZATION_SYNCHRONIZE, false, w!("Local\\SmoothShell.Active")).map(|h| CloseHandle(h)).is_ok() }
}

fn enabled(name: &str, fallback: bool) -> bool {
    let Some(root) = local() else { return false };
    let path = root.join(r"SmoothShell\settings.json");
    if !path.exists() {
        return fallback;
    }
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok())
        .and_then(|v| v.as_object().map(|settings| settings.get(name).map_or(fallback, |flag| flag.as_bool().unwrap_or(false))))
        .unwrap_or(false)
}

pub fn task_view_shortcut() -> bool {
    session() && enabled("TaskView", true) && local().is_some_and(|root| root.join(r"Programs\SmoothShell\SmoothTaskView.exe").is_file())
}

fn signal(name: PCWSTR) -> bool {
    unsafe {
        let Ok(event) = OpenEventW(EVENT_MODIFY_STATE, false, name) else { return false };
        let sent = SetEvent(event).is_ok();
        let _ = CloseHandle(event);
        sent
    }
}

pub fn dismiss_task_view() -> bool {
    signal(w!("Local\\SmoothShell.TaskView.Dismiss"))
}

pub fn switcher(arg: &str) -> bool {
    if !session() || (arg.is_empty() && !enabled("TaskView", true)) {
        return false;
    }
    if arg.is_empty() && (dismiss_task_view() || signal(w!("Local\\SmoothShell.Workspaces.show"))) {
        return true;
    }
    let Some(root) = local() else { return false };
    let mut cmd = Command::new(root.join(r"Programs\SmoothShell\SmoothTaskView.exe"));
    if !arg.is_empty() {
        cmd.arg(arg);
    }
    cmd.spawn().is_ok()
}

fn provider(name: &str) -> Option<Command> {
    if !enabled(name, false) || manager().is_none() {
        return None;
    }
    let path = PathBuf::from(std::env::var_os("ProgramFiles")?).join(name).join(format!("{name}.exe"));
    path.is_file().then(|| Command::new(path))
}

pub fn argus_shortcut() -> bool {
    session() && provider("Argus").is_some()
}

fn system_tool(target: &str, root: &Path) -> Option<&'static str> {
    let matches = |name: &str, relative: &str| target.eq_ignore_ascii_case(name) || target.eq_ignore_ascii_case(&root.join(relative).to_string_lossy());
    if matches("taskmgr.exe", r"System32\taskmgr.exe") {
        Some("Argus")
    } else if matches("explorer.exe", "explorer.exe") {
        Some("Arke")
    } else {
        None
    }
}

fn windows_page(target: &str) -> bool {
    target == "ms-screenclip:" || target.starts_with("ms-settings:")
}

pub fn open(target: &str) -> bool {
    if windows_page(target) && session() {
        return manager().is_some_and(|exe| Command::new(exe).args(["--windows", target]).spawn().is_ok());
    }
    let root = std::env::var_os("SystemRoot").map(PathBuf::from).unwrap_or_default();
    if let Some(name) = system_tool(target, &root) {
        return provider(name).is_some_and(|mut c| c.spawn().is_ok());
    }
    let path = Path::new(target);
    path.is_absolute() && provider("Arke").is_some_and(|mut c| path.is_dir() && c.arg(path).spawn().is_ok())
}

pub fn reveal(path: &str) -> bool {
    let p = Path::new(path);
    let (Some(folder), Some(name)) = (p.parent(), p.file_name()) else { return false };
    provider("Arke").is_some_and(|mut c| {
        let request = serde_json::json!({"v":1,"cmd":"open","path":folder.to_string_lossy(),"select":[name.to_string_lossy()]});
        c.arg("--api").arg(request.to_string()).spawn().is_ok()
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_system_targets_are_redirected() {
        assert!(windows_page("ms-settings:") && windows_page("ms-settings:display") && windows_page("ms-screenclip:"));
        assert!(!windows_page("https://example.org/ms-settings:") && !windows_page("ms-settings-other:"));
        let root = Path::new(r"C:\Windows");
        assert_eq!(system_tool(r"C:\WINDOWS\System32\Taskmgr.exe", root), Some("Argus"));
        assert_eq!(system_tool("explorer.exe", root), Some("Arke"));
        assert_eq!(system_tool(r"D:\tools\explorer.exe", root), None);
    }
}
