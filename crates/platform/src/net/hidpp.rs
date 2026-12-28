//! HID++ 2.0 battery and device information on Logitech USB receivers.
use super::{category, remember, Accessory, DeviceKind, Method, Profiles};
use std::fs::OpenOptions;
use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
use std::time::{Duration, Instant};
use windows::Devices::{Enumeration::DeviceInformation, HumanInterfaceDevice::HidDevice};
use windows::Win32::Foundation::{ERROR_IO_PENDING, HANDLE};
use windows::Win32::Storage::FileSystem::{ReadFile, WriteFile, FILE_FLAG_OVERLAPPED};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, GetOverlappedResultEx, OVERLAPPED};

// Only known receiver families on their HID++ long-report collections.
fn slots(path: &str) -> Option<u8> {
    let pid = path.strip_prefix(r"\\?\hid#vid_046d&pid_")?.split('&').next()?;
    match pid {
        "c52b" | "c532" | "c548" => Some(6),
        "c539" | "c53a" | "c53d" | "c53f" | "c541" | "c545" | "c547" | "c54d" | "c54f" => Some(1),
        _ => None,
    }
}

pub(super) fn discover(list: &mut Vec<Accessory>, known: &mut Profiles) {
    let native_count = list.len();
    for (page, usage) in [(0xff43, 0x0302), (0xff00, 2)] {
        let Ok(selector) = HidDevice::GetDeviceSelector(page, usage) else { continue };
        let Ok(devices) = DeviceInformation::FindAllAsyncAqsFilter(&selector).and_then(|op| op.join()) else { continue };
        for device in devices {
            let Ok(path) = device.Id() else { continue };
            let Some(count) = slots(&path.to_string().to_ascii_lowercase()) else { continue };
            let Ok(file) = OpenOptions::new().read(true).write(true).custom_flags(FILE_FLAG_OVERLAPPED.0).open(path.to_os_string()) else { continue };
            let handle = HANDLE(file.as_raw_handle());
            for slot in 1..=count {
                let Some((device, method)) = read_device(|req| query(handle, slot, req), known) else { continue };
                if !list[..native_count].iter().any(|d| d.name.eq_ignore_ascii_case(&device.name)) {
                    list.push(remember(known, device, method));
                }
            }
        }
    }
}

type Reply = [u8; 16];

fn read_device(mut ask: impl FnMut([u8; 4]) -> Option<Reply>, known: &Profiles) -> Option<(Accessory, Method)> {
    // Resolve feature indexes on every connection. A slot can be paired to a different device.
    let id = ask([0, 0x0d, 0, 5])?[0];
    if !(1..=0xfe).contains(&id) {
        return None;
    }
    let len = ask([id, 0x0d, 0, 0])?[0];
    if !(1..=96).contains(&len) {
        return None;
    }
    let mut bytes = Vec::with_capacity(len as usize);
    for offset in (0..len).step_by(16) {
        let part = ask([id, 0x1d, offset, 0])?;
        bytes.extend_from_slice(&part[..(len - offset).min(16) as usize]);
    }
    let name = String::from_utf8(bytes).ok()?;
    if name.trim().is_empty() || name.chars().any(char::is_control) {
        return None;
    }
    let saved = known.get(&name);
    let kind = saved.map(|p| p.kind).filter(|k| *k != DeviceKind::Other).unwrap_or_else(|| match ask([id, 0x2d, 0, 0]).map(|p| p[0]) {
        Some(0 | 2) => DeviceKind::Keys,
        Some(3..=5) => DeviceKind::Mouse,
        _ => category(&name),
    });
    let mut methods = [Method::HidppUnified, Method::HidppStatus];
    if saved.is_some_and(|p| p.method == Method::HidppStatus) {
        methods.reverse();
    }
    for method in methods {
        let unified = method == Method::HidppUnified;
        let feature = ask([0, 0x0d, 0x10, if unified { 4 } else { 0 }])?[0];
        if !(1..=0xfe).contains(&feature) {
            continue;
        }
        let info = ask([feature, 0x0d, 0, 0])?;
        let level = if unified {
            // State-of-charge support is optional. A placeholder zero must not trigger an alarm.
            if info[1] & 2 == 0 {
                continue;
            }
            ask([feature, 0x1d, 0, 0])?[0]
        } else {
            // Battery Status (0x1000) reserves zero for an unknown level.
            if info[0] == 0 {
                continue;
            }
            info[0]
        };
        if level <= 100 {
            return Some((Accessory { name, kind, level, coarse: false }, method));
        }
    }
    None
}

fn query(handle: HANDLE, slot: u8, request: [u8; 4]) -> Option<Reply> {
    let mut report = [0u8; 20];
    report[..6].copy_from_slice(&[0x11, slot, request[0], request[1], request[2], request[3]]);
    let deadline = Instant::now() + Duration::from_millis(100);
    let mut sending = true;
    while let Some(left) = deadline.checked_duration_since(Instant::now()) {
        let mut io = OVERLAPPED::default();
        let mut count = 0;
        // Only one operation per handle. Drain cancellation before dropping the buffer or OVERLAPPED.
        unsafe {
            let result = if sending { WriteFile(handle, Some(&report), None, Some(&mut io)) } else { ReadFile(handle, Some(&mut report), None, Some(&mut io)) };
            if result.is_err_and(|e| e.code() != ERROR_IO_PENDING.to_hresult()) {
                return None;
            }
            if GetOverlappedResultEx(handle, &io, &mut count, left.as_millis() as u32, false).is_err() {
                let _ = CancelIoEx(handle, Some(&io));
                let _ = GetOverlappedResult(handle, &io, &mut count, true);
                return None;
            }
        }
        if count != report.len() as u32 {
            return None;
        }
        if sending {
            sending = false;
        } else if report[..4] == [0x11, slot, request[0], request[1]] {
            return report[4..].try_into().ok();
        } else if report[..5] == [0x11, slot, 0xff, request[0], request[1]] {
            return None;
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_query_known_receivers() {
        assert_eq!(slots(r"\\?\hid#vid_046d&pid_c54f&mi_02&col02#test"), Some(1));
        assert_eq!(slots(r"\\?\hid#vid_046d&pid_c548&mi_02#test"), Some(6));
        assert_eq!(slots(r"\\?\hid#vid_046d&pid_ffff&mi_02#test"), None);
        assert_eq!(slots(r"\\?\hid#vid_0000&pid_c54f&mi_02#test"), None);
    }

    #[test]
    fn rediscover_a_device_without_reusing_its_charge() {
        let mut known = Profiles::new();
        let reply = |request: [u8; 4], cached: bool, level| {
            let mut r = [0; 16];
            match request {
                [0, 0x0d, 0, 5] => r[0] = 4,
                [4, 0x0d, 0, 0] => r[0] = 18,
                [4, 0x1d, 0, 0] => r = *b"PRO X3 SUPERSTRI",
                [4, 0x1d, 16, 0] => r[..2].copy_from_slice(b"KE"),
                [4, 0x2d, 0, 0] if !cached => r[0] = 3,
                [0, 0x0d, 0x10, 4] if !cached => r[0] = 7,
                [7, 0x0d, 0, 0] => r[1] = 2,
                [7, 0x1d, 0, 0] => r[0] = level,
                [0, 0x0d, 0x10, 0] => r[0] = 6,
                [6, 0x0d, 0, 0] => r[0] = level,
                _ => panic!("unexpected HID++ request"),
            }
            Some(r)
        };
        let (device, method) = read_device(|req| reply(req, false, 72), &known).unwrap();
        assert_eq!((device.kind, device.level, method), (DeviceKind::Mouse, 72, Method::HidppUnified));
        assert!(read_device(|req| reply(req, false, 101), &known).is_none());
        remember(&mut known, device, Method::HidppStatus);
        let json = serde_json::to_string(&known).unwrap();
        assert!(!json.contains("72"));
        let restored = serde_json::from_str(&json).unwrap();
        assert!(read_device(|_| None, &restored).is_none());
        assert!(read_device(
            |req| match req {
                [0, 0x0d, 0x10, 4] => Some([0; 16]),
                _ => reply(req, true, 0),
            },
            &restored
        )
        .is_none());
        let (current, _) = read_device(|req| reply(req, true, 12), &restored).unwrap();
        assert_eq!((current.kind, current.level), (DeviceKind::Mouse, 12));
    }

    #[test]
    #[ignore = "requires an awake PRO X3 SUPERSTRIKE on its LIGHTSPEED receiver"]
    fn live_receiver() {
        let mut known = Profiles::new();
        for _ in 0..2 {
            let devices = crate::net::accessories(&[], &mut known);
            let mouse = devices.iter().find(|d| d.name == "PRO X3 SUPERSTRIKE").unwrap();
            assert_eq!(mouse.kind, DeviceKind::Mouse);
            assert!(!mouse.coarse && mouse.level <= 100);
            println!("{} {}% {:?}", mouse.name, mouse.level, known[&mouse.name].method);
        }
    }
}
