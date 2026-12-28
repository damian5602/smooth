//! The bar runs as the interactive user. Only the optional reader requests elevation.
pub(crate) mod reader;
use std::path::Path;
use windows::core::{Interface, Result, BSTR};
use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, VARIANT_FALSE};
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER};
use windows::Win32::System::TaskScheduler::*;
use windows::Win32::System::Variant::VARIANT;

struct Logon {
    scheduler: ITaskService,
    folder: ITaskFolder,
    name: BSTR,
    account: BSTR,
}

impl Logon {
    fn connect() -> Result<Self> {
        unsafe {
            let scheduler: ITaskService = CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
            let empty = VARIANT::default();
            scheduler.Connect(&empty, &empty, &empty, &empty)?;
            let folder = scheduler.GetFolder(&BSTR::from("\\"))?;
            let domain = scheduler.ConnectedDomain()?;
            let user = scheduler.ConnectedUser()?;
            let name = BSTR::from(format!("Smooth - {domain} - {user}"));
            let account = if domain.is_empty() { user } else { BSTR::from(format!("{domain}\\{user}")) };
            Ok(Self { scheduler, folder, name, account })
        }
    }

    fn definition(&self, path: &Path) -> Result<ITaskDefinition> {
        unsafe {
            let task = self.scheduler.NewTask(0)?;
            let principal = task.Principal()?;
            principal.SetUserId(&self.account)?;
            principal.SetLogonType(TASK_LOGON_INTERACTIVE_TOKEN)?;
            principal.SetRunLevel(TASK_RUNLEVEL_LUA)?;
            task.Triggers()?.Create(TASK_TRIGGER_LOGON)?.cast::<ILogonTrigger>()?.SetUserId(&self.account)?;
            let settings = task.Settings()?;
            settings.SetDisallowStartIfOnBatteries(VARIANT_FALSE)?;
            settings.SetStopIfGoingOnBatteries(VARIANT_FALSE)?;
            settings.SetExecutionTimeLimit(&BSTR::from("PT0S"))?;
            settings.SetPriority(4)?;
            task.Actions()?.Create(TASK_ACTION_EXEC)?.cast::<IExecAction>()?.SetPath(&BSTR::from(path.to_string_lossy().as_ref()))?;
            Ok(task)
        }
    }
}

pub(super) fn enabled() -> Result<bool> {
    let logon = Logon::connect()?;
    unsafe { Ok(logon.folder.GetTask(&logon.name)?.Enabled()?.as_bool()) }
}

pub(super) fn register(path: &Path) -> Result<()> {
    let logon = Logon::connect()?;
    let task = logon.definition(path)?;
    let empty = VARIANT::default();
    unsafe {
        logon.folder.RegisterTaskDefinition(&logon.name, &task, TASK_CREATE_OR_UPDATE.0, &empty, &empty, TASK_LOGON_INTERACTIVE_TOKEN, &empty)?;
    }
    Ok(())
}

pub(super) fn remove() -> Result<()> {
    let logon = Logon::connect()?;
    match unsafe { logon.folder.DeleteTask(&logon.name, 0) } {
        Err(e) if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() => Ok(()),
        result => result,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires the Windows Task Scheduler service"]
    fn autostart_definition_is_per_user_without_registering_it() -> Result<()> {
        unsafe {
            windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_MULTITHREADED).ok()?;
            let logon = Logon::connect()?;
            let task = logon.definition(Path::new(r"C:\Program Files\Smooth & Test\smooth.exe"))?;
            let mut xml = BSTR::new();
            task.XmlText(&mut xml)?;
            let xml = xml.to_string();
            assert!(xml.contains("<LogonTrigger>") && xml.contains("InteractiveToken"));
            assert!(xml.contains("Smooth &amp; Test") && xml.contains("PT0S"));
            assert!(!xml.contains("HighestAvailable") && !xml.contains("<Delay>"));
        }
        Ok(())
    }
}
