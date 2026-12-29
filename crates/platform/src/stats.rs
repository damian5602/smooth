//! Processor, memory, disks, network traffic. Read only while something shows them.
mod counters;
pub mod traffic;
mod watts;
use std::collections::HashMap;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Diagnostics::ToolHelp::*;
use windows::Win32::System::Ioctl::*;
use windows::Win32::System::ProcessStatus::*;
use windows::Win32::System::SystemInformation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::IO::DeviceIoControl;

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Disk {
    pub letter: char,
    pub label: String,
    pub free: u64,
    pub total: u64,
    /// How much of the time the drive it is on was at work, 0–1.
    pub busy: f32,
}
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Stats {
    /// 0–1.
    pub cpu: f32,
    pub temperature: Option<f32>,
    pub gpu: Option<f32>,
    pub gpu_temperature: Option<f32>,
    pub cpu_watts: Option<f32>,
    pub gpu_watts: Option<f32>,
    pub at: i64,
    pub mem_used: u64,
    pub mem_total: u64,
    pub disks: Vec<Disk>,
    /// Bytes per second.
    pub down: f64,
    pub up: f64,
}
#[derive(Clone, Debug, PartialEq)]
pub struct Process {
    pub exe: String,
    pub cpu: f32,
    pub memory: u64,
}

#[derive(Default)]
pub struct Sampler {
    cpu: (u64, u64),
    counters: counters::Counters,
    net: Option<(u64, u64, Instant)>,
    /// Idle time and clock of each drive, by its number.
    drives: HashMap<u32, (i64, i64)>,
    /// `(creation_time, kernel + user)` per PID for `top()`.
    per_process: HashMap<u32, (u64, u64)>,
    process_total: u64,
    top_at: Option<Instant>,
    previous: HashMap<String, (f32, u64)>,
    pub spike: Option<String>,
    cpu_ready: bool,
}

fn ft(t: FILETIME) -> u64 {
    (t.dwHighDateTime as u64) << 32 | t.dwLowDateTime as u64
}
/// CPU time of currently live workers. Only queried by --diagnostics on the UI thread.
pub fn worker_ms() -> std::collections::BTreeMap<String, f64> {
    let mut totals = std::collections::BTreeMap::new();
    unsafe {
        let Ok(s) = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0) else { return totals };
        let mut e = THREADENTRY32 { dwSize: size_of::<THREADENTRY32>() as u32, ..Default::default() };
        let mut more = Thread32First(s, &mut e).is_ok();
        while more {
            if e.th32OwnerProcessID == std::process::id() {
                if let Ok(h) = OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, e.th32ThreadID) {
                    let (mut created, mut exit, mut kernel, mut user) = Default::default();
                    if GetProcessIdOfThread(h) == std::process::id() && GetThreadTimes(h, &mut created, &mut exit, &mut kernel, &mut user).is_ok() {
                        let name = if e.th32ThreadID == GetCurrentThreadId() {
                            "ui".to_string()
                        } else if let Ok(p) = GetThreadDescription(h) {
                            let name = p.to_string().unwrap_or_default();
                            let _ = LocalFree(Some(HLOCAL(p.0.cast())));
                            name
                        } else {
                            String::new()
                        };
                        *totals.entry(if name.is_empty() { "other".into() } else { name }).or_default() += (ft(kernel) + ft(user)) as f64 / 10000.;
                    }
                    let _ = CloseHandle(h);
                }
            }
            more = Thread32Next(s, &mut e).is_ok();
        }
        let _ = CloseHandle(s);
    }
    totals
}
#[test]
fn diagnostic_includes_the_calling_thread() {
    assert!(worker_ms().contains_key("ui"));
}

fn cpu_times() -> (u64, u64) {
    let (mut i, mut k, mut u) = Default::default();
    unsafe {
        let _ = GetSystemTimes(Some(&mut i), Some(&mut k), Some(&mut u));
    }
    // Kernel time includes idle time.
    (ft(i), ft(k) + ft(u))
}

impl Sampler {
    pub fn sample(&mut self, disks: bool, disk_activity: bool, cpu: bool, gpu: bool) -> Stats {
        let (idle, total) = cpu_times();
        let (di, dt) = (idle.saturating_sub(self.cpu.0), total.saturating_sub(self.cpu.1));
        let first = self.cpu.1 == 0;
        self.cpu = (idle, total);
        let mut m = MEMORYSTATUSEX { dwLength: size_of::<MEMORYSTATUSEX>() as u32, ..Default::default() };
        unsafe {
            let _ = GlobalMemoryStatusEx(&mut m);
        }
        let (rx, tx) = traffic();
        let now = Instant::now();
        let (mut down, mut up) = (0.0, 0.0);
        if let Some((r0, t0, at)) = self.net {
            let s = (now - at).as_secs_f64().max(0.001);
            (down, up) = (rx.saturating_sub(r0) as f64 / s, tx.saturating_sub(t0) as f64 / s);
        }
        self.net = Some((rx, tx, now));
        let mut list = if disks { self::disks() } else { vec![] };
        if disk_activity && !list.is_empty() {
            self.activity(&mut list);
        } else {
            self.drives.clear();
        }
        let (temperature, gpu, gpu_temperature) = self.counters.sample(cpu, gpu);
        Stats {
            at: crate::util::local_now(),
            temperature,
            gpu_temperature,
            cpu_watts: None,
            gpu_watts: self.counters.watts,
            gpu,
            cpu: if first || dt == 0 { 0.0 } else { 1.0 - di as f32 / dt as f32 },
            mem_used: m.ullTotalPhys - m.ullAvailPhys,
            mem_total: m.ullTotalPhys,
            disks: list,
            down,
            up,
        }
    }

    /// Partitions of one drive share its activity, as in Task Manager.
    fn activity(&mut self, disks: &mut [Disk]) {
        let mut seen = std::collections::HashMap::new();
        for d in disks {
            let Some(n) = drive(d.letter) else { continue };
            let Some(now) = seen.get(&n).copied().or_else(|| drive_times(n)) else { continue };
            seen.insert(n, now);
            d.busy = self.drives.get(&n).map_or(0.0, |was| busy(*was, now));
        }
        self.drives = seen;
    }

    /// Drop cached per-process timings so reopening the widget starts fresh.
    pub fn clear_top(&mut self) {
        self.per_process.clear();
        self.process_total = 0;
        self.top_at = None;
        self.previous.clear();
        self.cpu_ready = false;
        self.spike = None;
    }

    /// The hungriest programs, processes of one program added together.
    pub fn top(&mut self, n: usize, by_memory: bool) -> Vec<Process> {
        let now = Instant::now();
        // When the widget was closed (e.g. with no stats island on the bar), old deltas are stale.
        if self.top_at.is_some_and(|t| now.saturating_duration_since(t) > Duration::from_secs(12)) {
            self.clear_top();
        }
        let mut by_exe: HashMap<String, (f32, u64)> = HashMap::new();
        let mut seen = HashMap::with_capacity(self.per_process.len());
        let (_, total) = cpu_times();
        let dt = total.saturating_sub(self.process_total).max(1);
        let mut buf = [0u16; 1024];
        unsafe {
            let Ok(s) = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) else { return vec![] };
            let mut e = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
            let mut more = Process32FirstW(s, &mut e).is_ok();
            while more {
                let pid = e.th32ProcessID;
                if let Some(p) = (pid > 4).then(|| OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()).flatten() {
                    // The number Task Manager shows. Older builds do not know it and refuse the larger structure.
                    let mut c = PROCESS_MEMORY_COUNTERS_EX2::default();
                    if GetProcessMemoryInfo(p, &mut c as *mut _ as _, size_of::<PROCESS_MEMORY_COUNTERS_EX2>() as u32).is_err() {
                        let _ = GetProcessMemoryInfo(p, &mut c as *mut _ as _, size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32);
                        c.PrivateWorkingSetSize = c.PrivateUsage;
                    }
                    let (mut a, mut b, mut k, mut u) = Default::default();
                    let _ = GetProcessTimes(p, &mut a, &mut b, &mut k, &mut u);
                    let mut len = buf.len() as u32;
                    let exe = QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).map(|_| String::from_utf16_lossy(&buf[..len as usize])).unwrap_or_default();
                    let _ = CloseHandle(p);
                    let (created, used) = (ft(a), ft(k) + ft(u));
                    let cpu = process_cpu(self.per_process.get(&pid).copied(), created, used, dt);
                    seen.insert(pid, (created, used));
                    if !exe.is_empty() {
                        let entry = by_exe.entry(exe).or_insert((0.0, 0));
                        entry.0 += cpu;
                        entry.1 += c.PrivateWorkingSetSize as u64;
                    }
                }
                more = Process32NextW(s, &mut e).is_ok();
            }
            let _ = CloseHandle(s);
        }
        self.spike = None;
        let mut largest = 0.;
        self.previous.retain(|exe, _| by_exe.contains_key(exe));
        for (exe, &(cpu, mem)) in &by_exe {
            if let Some((old, bytes)) = self.previous.insert(exe.clone(), (cpu, mem)) {
                if let Some((weight, label)) = spike(if self.cpu_ready { cpu - old } else { 0. }, mem.saturating_sub(bytes)) {
                    if weight > largest {
                        largest = weight;
                        self.spike = Some(format!("{} · {label}", crate::util::file_stem(exe)));
                    }
                }
            }
        }
        self.cpu_ready = self.top_at.is_some();
        self.per_process = seen;
        self.process_total = total;
        self.top_at = Some(now);
        let mut out: Vec<Process> = by_exe.into_iter().map(|(exe, (cpu, memory))| Process { exe, cpu, memory }).collect();
        if by_memory {
            out.sort_by_key(|p| std::cmp::Reverse(p.memory));
        } else {
            out.sort_by(|a, b| b.cpu.total_cmp(&a.cpu).then(b.memory.cmp(&a.memory)));
        }
        out.truncate(n);
        out
    }
}

fn spike(cpu: f32, memory: u64) -> Option<(f32, String)> {
    let mb = memory / (1 << 20);
    if cpu >= 0.25 && cpu * 4. >= mb as f32 / 512. {
        Some((cpu * 4., format!("CPU +{:.0} pp", 100. * cpu)))
    } else if mb >= 512 {
        Some((mb as f32 / 512., format!("RAM +{mb} MiB")))
    } else {
        None
    }
}
#[test]
fn spike_limits() {
    assert!(spike(0.24, 511 << 20).is_none());
    assert!(spike(0.25, 0).unwrap().1.contains("CPU"));
    assert!(spike(0.1, 512 << 20).unwrap().1.contains("RAM"));
}
fn process_cpu(old: Option<(u64, u64)>, created: u64, used: u64, dt: u64) -> f32 {
    match old {
        // Ignore a reused PID so a new process does not inherit an old one's CPU delta.
        Some((old_created, old_used)) if old_created == created && dt > 0 => used.saturating_sub(old_used) as f32 / dt as f32,
        _ => 0.0,
    }
}

/// Windows batches per-app totals. Ask for the last minute, not a per-second rate.
pub fn network_apps() -> Result<Vec<(String, u64)>> {
    use windows::Foundation::DateTime;
    use windows::Networking::Connectivity::{NetworkInformation, NetworkUsageStates};
    let now = (crate::util::now() + 11_644_473_600) * 10_000_000;
    let profile = NetworkInformation::GetInternetConnectionProfile()?;
    let rows = profile.GetAttributedNetworkUsageAsync(DateTime { UniversalTime: now - 600_000_000 }, DateTime { UniversalTime: now }, NetworkUsageStates::default())?.join()?;
    Ok(rank_apps(rows.into_iter().filter_map(|row| {
        let id = row.AttributionId().ok()?.to_string();
        let name = row.AttributionName().unwrap_or_default().to_string();
        let label = if name.trim().is_empty() {
            let file = id.rsplit('\\').next()?;
            if file.to_ascii_lowercase().ends_with(".exe") {
                crate::util::file_stem(file)
            } else {
                file.to_owned()
            }
        } else {
            name
        };
        Some((label, row.BytesReceived().ok()?))
    })))
}

fn rank_apps(rows: impl Iterator<Item = (String, u64)>) -> Vec<(String, u64)> {
    let mut totals = HashMap::<String, u64>::new();
    for (name, bytes) in rows {
        if bytes > 0 && !name.trim().is_empty() {
            let total = totals.entry(name).or_default();
            *total = total.saturating_add(bytes);
        }
    }
    let mut apps: Vec<_> = totals.into_iter().collect();
    apps.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    apps.truncate(5);
    apps
}

fn traffic() -> (u64, u64) {
    unsafe {
        // Only the interface that leads to the internet; virtual ones would count twice.
        let mut i = 0u32;
        if GetBestInterface(u32::from_le_bytes([1, 1, 1, 1]), &mut i) != 0 {
            return (0, 0);
        }
        let mut row = MIB_IF_ROW2 { InterfaceIndex: i, ..Default::default() };
        if GetIfEntry2(&mut row).is_err() {
            return (0, 0);
        }
        (row.InOctets, row.OutOctets)
    }
}

/// The part of the time between two readings of (idle time, clock) that was not idle.
fn busy(was: (i64, i64), now: (i64, i64)) -> f32 {
    let (idle, time) = (now.0 - was.0, now.1 - was.1);
    if time <= 0 {
        return 0.0;
    }
    (1.0 - idle as f64 / time as f64).clamp(0.0, 1.0) as f32
}
/// Ask a drive something that needs no rights and does not wake it up.
fn ask<T: Default>(path: &str, code: u32) -> Option<T> {
    unsafe {
        let h = CreateFileW(&HSTRING::from(path), 0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, Default::default(), None).ok()?;
        let (mut out, mut n) = (T::default(), 0u32);
        let done = DeviceIoControl(h, code, None, 0, Some(&mut out as *mut T as _), size_of::<T>() as u32, Some(&mut n), None);
        let _ = CloseHandle(h);
        done.ok().map(|_| out)
    }
}
/// The number of the drive a letter is on. A volume over several drives has none.
fn drive(letter: char) -> Option<u32> {
    ask::<STORAGE_DEVICE_NUMBER>(&format!(r"\\.\{letter}:"), IOCTL_STORAGE_GET_DEVICE_NUMBER).map(|d| d.DeviceNumber)
}
fn drive_times(n: u32) -> Option<(i64, i64)> {
    ask::<DISK_PERFORMANCE>(&format!(r"\\.\PhysicalDrive{n}"), IOCTL_DISK_PERFORMANCE).map(|p| (p.IdleTime, p.QueryTime))
}

/// The letters of the disks that are built in, or behave like it.
pub(crate) fn fixed() -> Vec<char> {
    const FIXED: u32 = 3;
    let mask = unsafe { GetLogicalDrives() };
    let letters = (0..26u32).filter(|i| mask & (1 << i) != 0).map(|i| (b'A' + i as u8) as char);
    letters.filter(|l| unsafe { GetDriveTypeW(&HSTRING::from(format!("{l}:\\"))) == FIXED }).collect()
}
pub fn disks() -> Vec<Disk> {
    fixed()
        .into_iter()
        .filter_map(|letter| unsafe {
            let root = HSTRING::from(format!("{letter}:\\"));
            let (mut free, mut total) = (0u64, 0u64);
            GetDiskFreeSpaceExW(&root, Some(&mut free), Some(&mut total), None).ok()?;
            let mut b = [0u16; 64];
            let _ = GetVolumeInformationW(&root, Some(&mut b), None, None, None, None);
            (total > 0).then(|| Disk { letter, label: crate::util::text(&b), free, total, busy: 0.0 })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn network_ranking_combines_apps_and_limits_the_list() {
        let rows = [("a", 1), ("b", 7), ("a", 9), ("f", 3), ("c", 4), ("d", 2), ("e", 2), ("g", 0), ("", 20)];
        let apps = rank_apps(rows.into_iter().map(|(name, n)| (name.to_owned(), n)));
        assert_eq!(apps, [("a", 10), ("b", 7), ("c", 4), ("f", 3), ("d", 2)].map(|(name, n)| (name.to_owned(), n)));
        assert!(rank_apps([("idle".to_owned(), 0)].into_iter()).is_empty());
    }
    #[test]
    fn activity_is_the_time_not_idle() {
        assert_eq!(busy((0, 0), (75, 100)), 0.25);
        assert_eq!(busy((50, 100), (50, 200)), 1.0);
        // The two clocks are not read at the very same moment.
        assert_eq!(busy((0, 0), (101, 100)), 0.0);
        assert_eq!(busy((10, 100), (10, 100)), 0.0);
        // After a drive was taken out and another has its number.
        assert_eq!(busy((500, 900), (1, 2)), 0.0);
    }
    #[test]
    fn process_cpu_ignores_reused_pids_and_clears_state() {
        assert_eq!(process_cpu(None, 10, 50, 100), 0.0);
        assert_eq!(process_cpu(Some((10, 20)), 10, 45, 100), 0.25);
        assert_eq!(process_cpu(Some((10, 20)), 99, 45, 100), 0.0);
        let mut s = Sampler { process_total: 123, top_at: Some(Instant::now()), ..Default::default() };
        s.per_process.insert(42, (10, 20));
        s.clear_top();
        assert!(s.per_process.is_empty());
        assert_eq!(s.process_total, 0);
        assert!(s.top_at.is_none());
    }
    #[test]
    fn sample_skips_disks_and_clears_drive_history_when_unused() {
        let mut s = Sampler::default();
        s.drives.insert(0, (10, 20));
        let out = s.sample(false, false, false, false);
        assert!(out.disks.is_empty());
        assert!(s.drives.is_empty());
    }
}
