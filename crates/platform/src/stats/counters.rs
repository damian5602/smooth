//! Windows performance counters, owned by the stats worker.
use std::collections::HashMap;
use windows::core::{w, PCWSTR};
use windows::Wdk::Graphics::Direct3D::*;
use windows::Win32::Foundation::LUID;
use windows::Win32::System::Performance::*;

#[derive(Default)]
pub(super) struct Counters {
    pub watts: Option<f32>,
    power: super::watts::Drivers,
    temperature: Option<Counter>,
    precise: Option<Counter>,
    gpu: Option<Counter>,
}

impl Counters {
    pub fn sample(&mut self, cpu: bool, gpu: bool) -> (Option<f32>, Option<f32>, Option<f32>) {
        let zones = Counter::read(&mut self.precise, cpu, w!("\\Thermal Zone Information(*)\\High Precision Temperature"));
        let temperature = cpu_temperature(&zones, 10.0).or_else(|| {
            let zones = Counter::read(&mut self.temperature, cpu, w!("\\Thermal Zone Information(*)\\Temperature"));
            cpu_temperature(&zones, 1.0)
        });
        let engines = Counter::read(&mut self.gpu, gpu, w!("\\GPU Engine(*)\\Utilization Percentage"));
        let busiest = gpu_load(&engines);
        let sensor = busiest.and_then(|(name, _)| gpu_temperature(name));
        self.watts = sensor.and_then(|(_, address)| self.power.read(address?));
        (temperature, busiest.map(|(_, v)| v), sensor.and_then(|s| s.0))
    }
}

fn cpu_temperature(zones: &[(String, f64)], units: f64) -> Option<f32> {
    zones
        .iter()
        .filter_map(|(name, kelvin)| {
            // An anonymous ACPI zone (e.g. TZ00) may belong to the case or battery.
            let zone = name.rsplit(['.', '\\']).next()?.to_ascii_uppercase();
            let cpu = zone.strip_prefix("CPU").is_some_and(|s| s.bytes().all(|b| b.is_ascii_digit())) || matches!(zone.as_str(), "TCPU" | "CPUT" | "TZCPU");
            let c = (*kelvin / units - 273.15) as f32;
            (cpu && (-40.0..=150.0).contains(&c)).then_some(c)
        })
        .reduce(f32::max)
}

fn gpu_load(values: &[(String, f64)]) -> Option<(&str, f32)> {
    // Processes share engines. The busiest engine determines overall usage.
    let mut engines = HashMap::new();
    for (name, value) in values {
        if let Some((_, engine)) = name.split_once("_luid_") {
            *engines.entry(engine).or_insert(0.0) += value;
        }
    }
    engines.into_iter().max_by(|a, b| a.1.total_cmp(&b.1).then(a.0.cmp(b.0))).map(|(name, p)| (name, (p / 100.0).clamp(0.0, 1.0) as f32))
}

// Use the same physical GPU as the load counter on multi-adapter systems.
fn gpu_temperature(engine: &str) -> Option<(Option<f32>, Option<D3DKMT_ADAPTERADDRESS>)> {
    let (luid, rest) = engine.split_once("_phys_")?;
    let (high, low) = luid.split_once('_')?;
    let hex = |s: &str| u32::from_str_radix(s.strip_prefix("0x")?, 16).ok();
    let mut adapter = D3DKMT_OPENADAPTERFROMLUID { AdapterLuid: LUID { HighPart: hex(high)? as i32, LowPart: hex(low)? }, ..Default::default() };
    let mut data = D3DKMT_ADAPTER_PERFDATA { PhysicalAdapterIndex: rest.split_once('_')?.0.parse().ok()?, ..Default::default() };
    unsafe {
        D3DKMTOpenAdapterFromLuid(&mut adapter).ok().ok()?;
        let status = D3DKMTQueryAdapterInfo(&mut D3DKMT_QUERYADAPTERINFO {
            hAdapter: adapter.hAdapter,
            Type: KMTQAITYPE_ADAPTERPERFDATA,
            pPrivateDriverData: std::ptr::from_mut(&mut data).cast(),
            PrivateDriverDataSize: size_of::<D3DKMT_ADAPTER_PERFDATA>() as u32,
        });
        let mut pci = D3DKMT_ADAPTERADDRESS::default();
        let address = D3DKMTQueryAdapterInfo(&mut D3DKMT_QUERYADAPTERINFO {
            hAdapter: adapter.hAdapter,
            Type: KMTQAITYPE_ADAPTERADDRESS,
            pPrivateDriverData: std::ptr::from_mut(&mut pci).cast(),
            PrivateDriverDataSize: size_of::<D3DKMT_ADAPTERADDRESS>() as u32,
        })
        .is_ok()
        .then_some(pci);
        let _ = D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: adapter.hAdapter });
        Some(((status.is_ok() && (1..=1500).contains(&data.Temperature)).then_some(data.Temperature as f32 / 10.0), address))
    }
}

struct Counter {
    query: PDH_HQUERY,
    handle: PDH_HCOUNTER,
}

impl Drop for Counter {
    fn drop(&mut self) {
        unsafe {
            PdhCloseQuery(self.query);
        }
    }
}

impl Counter {
    fn open(path: PCWSTR) -> Option<Self> {
        unsafe {
            let mut query = PDH_HQUERY::default();
            if PdhOpenQueryW(None, 0, &mut query) != 0 {
                return None;
            }
            let mut c = Self { query, handle: PDH_HCOUNTER::default() };
            if PdhAddEnglishCounterW(query, path, 0, &mut c.handle) != 0 {
                return None;
            }
            Some(c)
        }
    }

    fn read(slot: &mut Option<Self>, enabled: bool, path: PCWSTR) -> Vec<(String, f64)> {
        if !enabled {
            *slot = None;
            return vec![];
        }
        if slot.is_none() {
            *slot = Self::open(path);
        }
        let Some(c) = slot else { return vec![] };
        unsafe {
            if PdhCollectQueryData(c.query) != 0 {
                return vec![];
            }
            let (mut bytes, mut n) = (0, 0);
            if PdhGetFormattedCounterArrayW(c.handle, PDH_FMT_DOUBLE, &mut bytes, &mut n, None) != PDH_MORE_DATA || bytes > 16 * 1024 * 1024 {
                return vec![];
            }
            // PDH stores the items and their UTF-16 names in the same aligned buffer.
            let mut buf = vec![PDH_FMT_COUNTERVALUE_ITEM_W::default(); (bytes as usize).div_ceil(size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>())];
            if PdhGetFormattedCounterArrayW(c.handle, PDH_FMT_DOUBLE, &mut bytes, &mut n, Some(buf.as_mut_ptr())) != 0 {
                return vec![];
            }
            buf.iter()
                .take(n as usize)
                .filter_map(|item| {
                    if item.FmtValue.CStatus > 1 || item.szName.is_null() {
                        return None;
                    }
                    let v = item.FmtValue.Anonymous.doubleValue;
                    if !v.is_finite() {
                        return None;
                    }
                    Some((item.szName.to_string().ok()?, v))
                })
                .collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_identified_cpu_zones_count() {
        assert_eq!(cpu_temperature(&[(r"\_TZ.TZ10".into(), 290.0), ("GPU0".into(), 350.0), ("CPU".into(), 0.0)], 1.0), None);
        assert_eq!(cpu_temperature(&[(r"\_TZ.CPU0".into(), 320.15), ("TCPU".into(), 325.15)], 1.0), Some(52.0));
    }
    #[test]
    fn gpu_uses_busiest_engine_across_processes() {
        assert_eq!(gpu_load(&[]), None);
        assert_eq!(cpu_temperature(&[("CPU1".into(), 3251.5)], 10.0), Some(52.0));
        assert_eq!(gpu_temperature("invalid"), None);
        assert_eq!(gpu_load(&[("pid_1_luid_a_eng_0".into(), 21.0), ("pid_2_luid_a_eng_0".into(), 34.0), ("pid_1_luid_b_eng_0".into(), 45.0)]), Some(("a_eng_0", 0.55)));
    }
}
