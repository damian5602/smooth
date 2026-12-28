//! Live TCP/UDP byte counts, in memory only. Keep neither endpoints nor payloads.
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use windows::core::{Error, Result, GUID, HSTRING, PCWSTR, PWSTR};
use windows::Win32::System::Diagnostics::Etw::*;

const NETWORK: GUID = GUID::from_u128(0x7dd42a49_5329_4832_8dfd_43d979153a88);
type Totals = Mutex<HashMap<u32, (u64, u64)>>;
pub type Sample = (u64, Vec<(u32, u32, u32)>);

#[derive(Clone, Debug, PartialEq)]
pub struct Rate {
    pub name: String,
    pub down: u64,
    pub up: u64,
}

pub fn rates((millis, data): Sample) -> Vec<Rate> {
    rank(
        millis,
        data.into_iter().filter_map(|(pid, down, up)| {
            let path = crate::util::process_path(pid)?;
            Some((crate::util::file_stem(&path), down, up))
        }),
    )
}

fn rank(millis: u64, rows: impl Iterator<Item = (String, u32, u32)>) -> Vec<Rate> {
    let mut totals: HashMap<String, (u64, u64)> = HashMap::new();
    for (name, down, up) in rows {
        if !name.is_empty() && (down != 0 || up != 0) {
            let pair = totals.entry(name).or_default();
            pair.0 += down as u64;
            pair.1 += up as u64;
        }
    }
    let rate = |n: u64| n * 1000 / millis.max(1);
    let mut rates: Vec<_> = totals.into_iter().map(|(name, (rx, tx))| Rate { name, down: rate(rx), up: rate(tx) }).collect();
    rates.sort_by(|a, b| (b.down + b.up).cmp(&(a.down + a.up)).then(a.name.cmp(&b.name)));
    rates.truncate(5);
    rates
}

fn count(id: u16, data: &[u8], totals: &Totals) {
    // Microsoft-Windows-Kernel-Network manifest: PID, size, destination, source.
    let send = match id {
        10 | 26 | 42 | 58 => true,
        11 | 27 | 43 | 59 => false,
        _ => return,
    };
    if matches!(id, 26 | 27 | 58 | 59) {
        let local = std::net::Ipv6Addr::LOCALHOST.octets();
        if data.len() < 40 || data[8..24] == local || data[24..40] == local {
            return;
        }
    } else if data.len() < 16 || data[8] == 127 || data[12] == 127 {
        return;
    }
    let pid = u32::from_le_bytes(data[..4].try_into().unwrap());
    let bytes = u32::from_le_bytes(data[4..8].try_into().unwrap()) as u64;
    if pid != 0 && bytes != 0 {
        if let Ok(mut map) = totals.lock() {
            let pair = map.entry(pid).or_default();
            if send {
                pair.1 += bytes;
            } else {
                pair.0 += bytes;
            }
        }
    }
}

unsafe extern "system" fn record(event: *mut EVENT_RECORD) {
    unsafe {
        let e = &*event;
        if e.EventHeader.ProviderId == NETWORK && !e.UserData.is_null() && !e.UserContext.is_null() {
            count(e.EventHeader.EventDescriptor.Id, std::slice::from_raw_parts(e.UserData.cast(), e.UserDataLength as usize), &*e.UserContext.cast::<Totals>());
        }
    }
}

#[repr(C)]
struct Properties {
    trace: EVENT_TRACE_PROPERTIES,
    name: [u16; 128],
}
impl Properties {
    fn new() -> Self {
        let mut trace = EVENT_TRACE_PROPERTIES::default();
        trace.Wnode.BufferSize = size_of::<Self>() as u32;
        trace.Wnode.Flags = WNODE_FLAG_TRACED_GUID;
        trace.Wnode.ClientContext = 1;
        trace.LoggerNameOffset = size_of::<EVENT_TRACE_PROPERTIES>() as u32;
        trace.LogFileMode = EVENT_TRACE_REAL_TIME_MODE | EVENT_TRACE_NO_PER_PROCESSOR_BUFFERING;
        trace.FlushTimer = 1;
        Self { trace, name: [0; 128] }
    }
}

pub struct Meter {
    session: CONTROLTRACE_HANDLE,
    totals: Arc<Totals>,
}

impl Meter {
    pub fn open() -> Result<Self> {
        let name = HSTRING::from(format!("Smooth network {}", std::process::id()));
        let mut props = Properties::new();
        let mut session = CONTROLTRACE_HANDLE::default();
        unsafe {
            StartTraceW(&mut session, &name, &mut props.trace).ok()?;
            let meter = Self { session, totals: Arc::default() };
            EnableTraceEx2(session, &NETWORK, EVENT_CONTROL_CODE_ENABLE_PROVIDER.0, TRACE_LEVEL_VERBOSE as u8, 0x30, 0, 0, None).ok()?;
            let totals = meter.totals.clone();
            let mut input = EVENT_TRACE_LOGFILEW { LoggerName: PWSTR(name.as_ptr().cast_mut()), Context: Arc::as_ptr(&totals).cast_mut().cast(), ..Default::default() };
            input.Anonymous1.ProcessTraceMode = PROCESS_TRACE_MODE_REAL_TIME | PROCESS_TRACE_MODE_EVENT_RECORD;
            input.Anonymous2.EventRecordCallback = Some(record);
            let trace = OpenTraceW(&mut input);
            if trace.Value == u64::MAX {
                return Err(Error::from_thread());
            }
            // Keep the callback context alive until the consumer has drained its last buffer.
            if let Err(e) = std::thread::Builder::new().name("network-bytes".into()).spawn(move || {
                let _ = ProcessTrace(&[trace], None, None);
                let _ = CloseTrace(trace);
                drop(totals);
            }) {
                let _ = CloseTrace(trace);
                return Err(e.into());
            }
            Ok(meter)
        }
    }

    pub fn take(&self) -> HashMap<u32, (u64, u64)> {
        std::mem::take(&mut *self.totals.lock().unwrap())
    }
}

impl Drop for Meter {
    fn drop(&mut self) {
        unsafe {
            let _ = ControlTraceW(self.session, PCWSTR::null(), &mut Properties::new().trace, EVENT_TRACE_CONTROL_STOP);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn aggregates_only_data_events_and_skips_loopback() {
        let totals = Totals::default();
        let mut d = [0; 40];
        d[0] = 45;
        d[4] = 64;
        for id in [10, 11, 12, 27, 42, 43, 58, 59] {
            count(id, &d, &totals);
        }
        d[12] = 127;
        count(11, &d, &totals);
        count(27, &d[..20], &totals);
        assert_eq!(totals.lock().unwrap()[&45], (256, 192));
    }

    #[test]
    fn rates_combine_processes_before_limiting_the_list() {
        let data = [("a", 10, 8), ("b", 22, 0), ("a", 9, 5), ("c", 0, 16), ("d", 7, 1), ("e", 2, 4), ("f", 1, 1)];
        let rows = rank(2000, data.into_iter().map(|(s, d, u)| (s.to_string(), d, u)));
        assert_eq!(rows.len(), 5);
        assert_eq!(rows[0], Rate { name: "a".into(), down: 9, up: 6 });
        assert_eq!(rows[2].name, "c");
    }

    #[test]
    #[ignore = "requires permission to read Windows network event counters"]
    fn live_meter() -> Result<()> {
        let meter = Meter::open()?;
        std::thread::sleep(std::time::Duration::from_secs(5));
        let sample = meter.take();
        assert!(!sample.is_empty(), "No network samples during live check");
        println!("{} PIDs, {} received bytes, {} sent bytes", sample.len(), sample.values().map(|p| p.0).sum::<u64>(), sample.values().map(|p| p.1).sum::<u64>());
        Ok(())
    }
}
