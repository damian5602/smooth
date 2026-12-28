//! Optional AMD Zen temperature reader. Only the sensor helper loads PawnIO.
use crate::{apps, util, web};
use std::path::PathBuf;
use std::time::Duration;
use windows::core::{s, w, HRESULT, HSTRING, PCSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const SAMPLE: u32 = WM_APP + 3;
pub const FAILED: isize = -1;
const MODULE: &[u8] = include_bytes!("../vendor/pawnio/AMDFamily17.bin");

pub fn supported() -> bool {
    #[cfg(target_arch = "x86_64")]
    {
        use std::arch::x86_64::__cpuid;
        let vendor = __cpuid(0);
        let id = __cpuid(1).eax;
        let family = ((id >> 8) & 15) + ((id >> 20) & 255);
        (vendor.ebx, vendor.edx, vendor.ecx) == (0x68747541, 0x69746e65, 0x444d4163) && matches!(family, 0x17 | 0x19 | 0x1a)
    }
    #[cfg(not(target_arch = "x86_64"))]
    false
}

fn library() -> Option<PathBuf> {
    Some(apps::program_files()?.join("PawnIO").join("PawnIOLib.dll"))
}
pub fn installed() -> bool {
    library().is_some_and(|p| p.is_file())
}

pub fn install() -> bool {
    let url = "https://github.com/namazso/PawnIO.Setup/releases/download/2.2.0/PawnIO_setup.exe";
    let Ok(bytes) = web::fetch(url, 16 << 20, |_| {}) else { return false };
    if util::sha256(&bytes) != "1f519a22e47187f70a1379a48ca604981c4fcf694f4e65b734aaa74a9fba3032" {
        return false;
    }
    use std::io::Write;
    let dir = std::env::temp_dir().join(format!("Smooth-PawnIO-{}-{}", std::process::id(), util::now()));
    if std::fs::create_dir(&dir).is_err() {
        return false;
    }
    let path = dir.join("PawnIO_setup.exe");
    if std::fs::File::create_new(&path).and_then(|mut file| file.write_all(&bytes)).is_err() {
        return false;
    }
    use windows::Win32::UI::Shell::*;
    let name = HSTRING::from(path.as_os_str());
    let mut launch = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC,
        lpFile: windows::core::PCWSTR(name.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe {
        if ShellExecuteExW(&mut launch).is_err() {
            return false;
        }
        let done = WaitForSingleObject(launch.hProcess, 600_000) == WAIT_OBJECT_0;
        let _ = CloseHandle(launch.hProcess);
        if !done {
            return false;
        }
    }
    let _ = std::fs::remove_file(path);
    let _ = std::fs::remove_dir(dir);
    installed()
}

fn tctl(value: u32) -> Option<f32> {
    if value == 0 || value == u32::MAX {
        return None;
    }
    let offset = if value & (1 << 19) != 0 || value & 0x30000 == 0x30000 { 49. } else { 0. };
    let temp = (value >> 21) as f32 * 0.125 - offset;
    (0.0..=125.0).contains(&temp).then_some(temp)
}

type Open = unsafe extern "system" fn(*mut HANDLE) -> HRESULT;
type Load = unsafe extern "system" fn(HANDLE, *const u8, usize) -> HRESULT;
type Execute = unsafe extern "system" fn(HANDLE, PCSTR, *const u64, usize, *mut u64, usize, *mut usize) -> HRESULT;
type Close = unsafe extern "system" fn(HANDLE) -> HRESULT;
struct Sensor {
    handle: HANDLE,
    pci: HANDLE,
    execute: Execute,
    close: Close,
}
impl Drop for Sensor {
    fn drop(&mut self) {
        unsafe {
            let _ = (self.close)(self.handle);
            let _ = CloseHandle(self.pci);
        }
    }
}

impl Sensor {
    fn open() -> Option<Self> {
        if !supported() {
            return None;
        }
        let path = library()?;
        // PawnIOLib.h from the official installer. The library lives for this helper's lifetime.
        unsafe {
            let lib = LoadLibraryExW(&HSTRING::from(path.as_os_str()), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
            type Proc = unsafe extern "system" fn() -> isize;
            let open = std::mem::transmute::<Proc, Open>(GetProcAddress(lib, s!("pawnio_open"))?);
            let load = std::mem::transmute::<Proc, Load>(GetProcAddress(lib, s!("pawnio_load"))?);
            let execute = std::mem::transmute::<Proc, Execute>(GetProcAddress(lib, s!("pawnio_execute"))?);
            let close = std::mem::transmute::<Proc, Close>(GetProcAddress(lib, s!("pawnio_close"))?);
            let mut handle = HANDLE::default();
            open(&mut handle).ok().ok()?;
            let Ok(pci) = CreateMutexW(None, false, w!("Global\\Access_PCI")) else {
                let _ = close(handle);
                return None;
            };
            let sensor = Self { handle, pci, execute, close };
            load(handle, MODULE.as_ptr(), MODULE.len()).ok().ok()?;
            Some(sensor)
        }
    }

    fn sample(&self) -> Option<f32> {
        let mut raw = 0u64;
        let mut count = 0;
        unsafe {
            if !matches!(WaitForSingleObject(self.pci, 20), WAIT_OBJECT_0 | WAIT_ABANDONED) {
                return None;
            }
            let result = (self.execute)(self.handle, s!("ioctl_read_smn"), &0x59800, 1, &mut raw, 1, &mut count);
            let _ = ReleaseMutex(self.pci);
            result.ok().ok()?;
        }
        (count == 1).then(|| tctl(raw as u32)).flatten()
    }
}

/// The host requests one sample at a time. No addresses, commands or paths come from the UI.
pub fn serve(h: HWND, pid: u32, session: usize) {
    if h.is_invalid() || pid == 0 || session == 0 {
        return;
    }
    let send = |value| unsafe {
        let mut owner = 0;
        let mut answer = 0;
        GetWindowThreadProcessId(h, Some(&mut owner));
        if owner != pid || SendMessageTimeoutW(h, SAMPLE, WPARAM(session), LPARAM(value), SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT, 3000, Some(&mut answer)).0 == 0 {
            0
        } else {
            answer
        }
    };
    let Some(sensor) = Sensor::open() else {
        send(FAILED);
        return;
    };
    let mut demand = send(0);
    let mut misses = 0;
    while demand != 0 {
        let mut sample = 0;
        if demand == 2 {
            if let Some(t) = sensor.sample() {
                misses = 0;
                sample = (t * 100.).round() as isize + 1;
            } else {
                misses += 1;
                if misses >= 5 {
                    send(FAILED);
                    break;
                }
            }
        }
        demand = send(sample);
        std::thread::sleep(Duration::from_millis(750));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn zen_tctl_and_signed_module() {
        assert_eq!(tctl(400 << 21), Some(50.));
        assert_eq!(tctl((992 << 21) | (1 << 19)), Some(75.));
        assert_eq!(tctl(u32::MAX), None);
        assert_eq!(tctl(0), None);
        assert_eq!(util::sha256(MODULE), "dae74615761b78bdf064dfb3e136252ddcc6fc727d88f14738d0e5800d427a91");
    }
}
