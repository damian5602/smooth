//! Optional Smooth Shell integration. A missing component leaves the native action intact.
use std::path::{Path, PathBuf};
use std::process::Command;
use windows::core::w;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{OpenEventW, SYNCHRONIZATION_SYNCHRONIZE};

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

pub fn switcher(arg: &str) -> bool {
    if !session() || (arg.is_empty() && !enabled("TaskView", true)) {
        return false;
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

pub fn open(target: &str) -> bool {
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
        let root = Path::new(r"C:\Windows");
        assert_eq!(system_tool(r"C:\WINDOWS\System32\Taskmgr.exe", root), Some("Argus"));
        assert_eq!(system_tool("explorer.exe", root), Some("Arke"));
        assert_eq!(system_tool(r"D:\tools\explorer.exe", root), None);
    }
}
