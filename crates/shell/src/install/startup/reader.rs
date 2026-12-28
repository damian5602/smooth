//! Per-user tasks for the two fixed, independently approved readers.
use super::{Interface, Logon, Result, BSTR, VARIANT};
use smooth_platform::pawnio;
use std::fs::{self, File};
use std::os::windows::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;
use windows::core::{w, Error, HSTRING, PCWSTR, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Security::Authorization::ConvertSidToStringSidW;
use windows::Win32::Security::*;
use windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::TaskScheduler::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Shell::*;

pub const READ: &str = "--pawnio-reader";
pub const SETUP: &str = "--pawnio-setup";
pub const REMOVE: &str = "--pawnio-remove";

pub const NET_READ: &str = "--network-reader";
pub const NET_SETUP: &str = "--network-setup";
pub const BOTH_SETUP: &str = "--setup-readers";
pub const NET_REMOVE: &str = "--network-remove";

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    PawnIo,
    Network,
}

fn sid() -> Result<String> {
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        // TOKEN_USER followed by a variable-length SID. Keep the token structure aligned.
        let mut data = [0usize; 32];
        let mut n = 0;
        let result = GetTokenInformation(token, TokenUser, Some(data.as_mut_ptr().cast()), size_of_val(&data) as u32, &mut n);
        let _ = CloseHandle(token);
        result?;
        let user = &*data.as_ptr().cast::<TOKEN_USER>();
        let mut text = PWSTR::null();
        ConvertSidToStringSidW(user.User.Sid, &mut text)?;
        let value = text.to_string();
        let _ = LocalFree(Some(HLOCAL(text.0.cast())));
        Ok(value?)
    }
}

struct Reader {
    kind: Kind,
    logon: Logon,
    sid: String,
    path: PathBuf,
}

impl Reader {
    fn connect(kind: Kind) -> Result<Self> {
        let sid = sid()?;
        let mut logon = Logon::connect()?;
        let name = match kind {
            Kind::PawnIo => "Smooth PawnIO",
            Kind::Network => "Smooth Network",
        };
        logon.name = BSTR::from(format!("{name} - {sid}"));
        let path = smooth_platform::apps::program_files().ok_or(E_FAIL)?.join(name).join(format!("Reader-{sid}.exe"));
        Ok(Self { kind, logon, sid, path })
    }

    fn command(&self) -> &'static str {
        match self.kind {
            Kind::PawnIo => READ,
            Kind::Network => NET_READ,
        }
    }

    fn definition(&self) -> Result<ITaskDefinition> {
        let task = self.logon.definition(&self.path)?;
        unsafe {
            if self.kind == Kind::Network {
                task.Triggers()?.Clear()?;
            }
            task.Principal()?.SetRunLevel(TASK_RUNLEVEL_HIGHEST)?;
            task.Settings()?.SetMultipleInstances(TASK_INSTANCES_IGNORE_NEW)?;
            task.Settings()?.SetAllowDemandStart(VARIANT_TRUE)?;
            let action = task.Actions()?.get_Item(1)?.cast::<IExecAction>()?;
            action.SetArguments(&BSTR::from(self.command()))?;
            action.SetWorkingDirectory(&BSTR::from(self.path.parent().unwrap().to_string_lossy().as_ref()))?;
        }
        Ok(task)
    }

    fn registered(&self) -> Result<Option<IRegisteredTask>> {
        unsafe {
            let task = match self.logon.folder.GetTask(&self.logon.name) {
                Err(e) if e.code() == ERROR_FILE_NOT_FOUND.to_hresult() => return Ok(None),
                result => result?,
            };
            let definition = task.Definition()?;
            let mut level = TASK_RUNLEVEL_LUA;
            definition.Principal()?.RunLevel(&mut level)?;
            let actions = definition.Actions()?;
            let mut count = 0;
            actions.Count(&mut count)?;
            let action = actions.get_Item(1)?.cast::<IExecAction>()?;
            let (mut path, mut args) = (BSTR::new(), BSTR::new());
            action.Path(&mut path)?;
            action.Arguments(&mut args)?;
            let mut dir = BSTR::new();
            action.WorkingDirectory(&mut dir)?;
            if level != TASK_RUNLEVEL_HIGHEST || count != 1 || Path::new(&path.to_string()) != self.path || args != self.command() || Path::new(&dir.to_string()) != self.path.parent().unwrap() {
                return Err(E_ACCESSDENIED.into());
            }
            Ok(Some(task))
        }
    }

    fn directory(&self) -> Result<()> {
        let dir = self.path.parent().unwrap();
        let meta = fs::symlink_metadata(dir)?;
        if !meta.is_dir() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
            return Err(E_ACCESSDENIED.into());
        }
        Ok(())
    }

    fn permissions(&self) -> String {
        // Only administrators may change the action. The unelevated account can read and run it.
        format!("O:BAG:BAD:P(A;;FA;;;SY)(A;;FA;;;BA)(A;;GRGX;;;{})", self.sid)
    }

    fn install(&self) -> Result<()> {
        let task = self.definition()?;
        let dir = self.path.parent().unwrap();
        if !dir.exists() {
            fs::create_dir(dir)?;
        }
        self.directory()?;
        let existing = self.registered()?;
        let src = std::env::current_exe()?;
        let create = !self.path.try_exists()?;
        if !create {
            let meta = fs::symlink_metadata(&self.path)?;
            if !meta.is_file() || meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 || (existing.is_none() && fs::read(&src)? != fs::read(&self.path)?) {
                return Err(E_ACCESSDENIED.into());
            }
        }
        // Create the destination with inherited Program Files permissions. Never copy a user ACL.
        let mut dest = if create { Some(File::create_new(&self.path)?) } else { None };
        let install = || -> Result<()> {
            if let Some(mut file) = dest.take() {
                std::io::copy(&mut File::open(src)?, &mut file)?;
                file.sync_all()?;
            }
            let acl = self.permissions();
            let empty = VARIANT::default();
            let flags = if existing.is_some() { TASK_UPDATE } else { TASK_CREATE };
            unsafe {
                self.logon.folder.RegisterTaskDefinition(
                    &self.logon.name,
                    &task,
                    flags.0 | TASK_DONT_ADD_PRINCIPAL_ACE.0,
                    &empty,
                    &empty,
                    TASK_LOGON_INTERACTIVE_TOKEN,
                    &VARIANT::from(acl.as_str()),
                )?;
            }
            Ok(())
        };
        let result = install();
        if create && result.is_err() {
            let _ = fs::remove_file(&self.path);
        }
        result
    }

    fn remove(&self) -> Result<()> {
        if let Some(task) = self.registered()? {
            unsafe {
                if self.kind == Kind::Network {
                    // Let the reader stop its ETW session before removing the task.
                    for _ in 0..30 {
                        if task.State()? != TASK_STATE_RUNNING {
                            break;
                        }
                        std::thread::sleep(Duration::from_millis(100));
                    }
                    if task.State()? == TASK_STATE_RUNNING {
                        return Err(E_FAIL.into());
                    }
                } else if task.State()? == TASK_STATE_RUNNING {
                    task.Stop(0)?;
                }
                self.logon.folder.DeleteTask(&self.logon.name, 0)?;
            }
        }
        if self.path.try_exists()? {
            self.directory()?;
            for _ in 0..30 {
                match fs::remove_file(&self.path) {
                    Ok(()) => break,
                    Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => std::thread::sleep(Duration::from_millis(100)),
                    Err(e) => return Err(e.into()),
                }
            }
            if self.path.try_exists()? {
                return Err(E_ACCESSDENIED.into());
            }
            let _ = fs::remove_dir(self.path.parent().unwrap());
        }
        Ok(())
    }
}

/// Refuse a different account entered at the UAC prompt. Never accept a path or task command.
pub fn configure(action: &str, requested_sid: &str) -> Result<()> {
    unsafe {
        CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
        if !IsUserAnAdmin().as_bool() || sid()? != requested_sid {
            return Err(E_ACCESSDENIED.into());
        }
    }
    if action == BOTH_SETUP && pawnio::supported() && pawnio::installed() {
        Reader::connect(Kind::PawnIo)?.install()?;
        return Reader::connect(Kind::Network)?.install();
    }
    let kind = if matches!(action, NET_SETUP | NET_REMOVE) { Kind::Network } else { Kind::PawnIo };
    let reader = Reader::connect(kind)?;
    match action {
        SETUP if pawnio::installed() && pawnio::supported() => reader.install(),
        NET_SETUP => reader.install(),
        REMOVE | NET_REMOVE => reader.remove(),
        _ => Err(E_INVALIDARG.into()),
    }
}

fn approve(action: &str, sid: &str) -> Result<()> {
    let path = HSTRING::from(std::env::current_exe()?.as_os_str());
    let args = HSTRING::from(format!("{action} {sid}"));
    let mut launch = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(path.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        ..Default::default()
    };
    unsafe {
        ShellExecuteExW(&mut launch)?;
        let mut code = 1;
        let wait = WaitForSingleObject(launch.hProcess, 60_000);
        let status = GetExitCodeProcess(launch.hProcess, &mut code);
        let _ = CloseHandle(launch.hProcess);
        status?;
        if wait != WAIT_OBJECT_0 || code != 0 {
            return Err(Error::from(E_FAIL));
        }
    }
    Ok(())
}

pub fn ready(kind: Kind) -> bool {
    let Ok(r) = Reader::connect(kind) else { return false };
    r.directory().is_ok() && r.path.is_file() && r.registered().ok().flatten().is_some_and(|t| unsafe { t.Enabled().is_ok_and(|v| v.as_bool()) })
}

pub fn prepare(cpu: bool, net: bool) -> Result<()> {
    let action = match (cpu && !ready(Kind::PawnIo), net && !ready(Kind::Network)) {
        (true, true) => BOTH_SETUP,
        (true, false) => SETUP,
        (false, true) => NET_SETUP,
        (false, false) => return Ok(()),
    };
    approve(action, &sid()?)
}

pub fn disable(kind: Kind) -> Result<()> {
    let reader = Reader::connect(kind)?;
    if reader.path.try_exists()? || reader.registered()?.is_some() {
        approve(if kind == Kind::Network { NET_REMOVE } else { REMOVE }, &reader.sid)?;
    }
    Ok(())
}

pub fn task(kind: Kind, setup: bool) -> Result<IRegisteredTask> {
    let reader = Reader::connect(kind)?;
    let mut task = reader.registered()?;
    if setup && (!reader.path.is_file() || !task.as_ref().is_some_and(|t| unsafe { t.Enabled().is_ok_and(|v| v.as_bool()) })) {
        approve(if kind == Kind::Network { NET_SETUP } else { SETUP }, &reader.sid)?;
        task = reader.registered()?;
    }
    let task = task.ok_or(ERROR_FILE_NOT_FOUND.to_hresult())?;
    reader.directory()?;
    Ok(task)
}

pub fn start(task: &IRegisteredTask, connected: impl Fn() -> bool) -> Result<()> {
    // A previous instance can still be releasing the sensor when the bar restarts.
    for _ in 0..2 {
        if !connected() && unsafe { task.State()? } != TASK_STATE_RUNNING {
            unsafe {
                task.Run(&VARIANT::default())?;
            }
        }
        for _ in 0..50 {
            if connected() {
                return Ok(());
            }
            std::thread::sleep(Duration::from_millis(100));
        }
    }
    Err(E_FAIL.into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Security::Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1};

    #[test]
    #[ignore = "requires the Windows Task Scheduler service"]
    fn reader_definition_and_permissions_without_registering_it() -> Result<()> {
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()?;
            let network = Reader::connect(Kind::Network)?;
            let mut xml = BSTR::new();
            network.definition()?.XmlText(&mut xml)?;
            let xml = xml.to_string();
            assert!(xml.contains("HighestAvailable") && xml.contains(NET_READ));
            assert!(!xml.contains("LogonTrigger") && !xml.contains(READ));
            let reader = Reader::connect(Kind::PawnIo)?;
            assert_ne!(reader.path, network.path);
            assert_ne!(reader.logon.name, network.logon.name);
            assert_eq!(reader.sid, sid()?);
            assert!(reader.sid.starts_with("S-1-"));
            let task = reader.definition()?;
            let mut xml = BSTR::new();
            task.XmlText(&mut xml)?;
            let xml = xml.to_string();
            assert!(xml.contains("<LogonTrigger>") && xml.contains("InteractiveToken"));
            assert!(xml.contains("HighestAvailable") && xml.contains("IgnoreNew"));
            assert!(xml.contains(&format!("<Command>{}</Command>", reader.path.display())));
            assert!(xml.contains(&format!("<Arguments>{READ}</Arguments>")));
            assert!(!xml.contains(SETUP) && !xml.contains(REMOVE) && !xml.contains("$(Arg"));
            let acl = reader.permissions();
            assert!(acl.ends_with(&format!("(A;;GRGX;;;{})", reader.sid)));
            let mut descriptor = PSECURITY_DESCRIPTOR::default();
            ConvertStringSecurityDescriptorToSecurityDescriptorW(&HSTRING::from(acl), SDDL_REVISION_1, &mut descriptor, None)?;
            let _ = LocalFree(Some(HLOCAL(descriptor.0)));
        }
        Ok(())
    }
}
