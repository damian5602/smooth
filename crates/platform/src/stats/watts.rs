//! D3DKMT Power is relative to TDP. Ask the installed driver for watts on the same PCI device.
use std::{
    cell::OnceCell,
    ffi::{c_void, CString},
};
use windows::{
    core::{s, w},
    Wdk::Graphics::Direct3D::D3DKMT_ADAPTERADDRESS as Address,
    Win32::{Foundation::*, System::LibraryLoader::*},
};

#[derive(Default)]
pub(super) struct Drivers {
    amd: OnceCell<Option<Amd>>,
    nvidia: OnceCell<Option<Nvidia>>,
}
impl Drivers {
    pub fn read(&self, p: Address) -> Option<f32> {
        if p.BusNumber > 255 || p.DeviceNumber > 31 || p.FunctionNumber > 7 {
            return None;
        }
        self.amd.get_or_init(Amd::open).as_ref().and_then(|a| a.read(p)).or_else(|| self.nvidia.get_or_init(Nvidia::open).as_ref()?.read(p)).filter(|w| (0.1..=2000.).contains(w))
    }
}
struct Library(HMODULE);
impl Drop for Library {
    fn drop(&mut self) {
        unsafe {
            let _ = FreeLibrary(self.0);
        }
    }
}
macro_rules! proc {
    ($lib:ident,$name:literal,$ty:ty) => {
        std::mem::transmute::<unsafe extern "system" fn() -> isize, $ty>(GetProcAddress($lib.0, s!($name))?)
    };
}
type Context = *mut c_void;
type Destroy = unsafe extern "C" fn(Context) -> i32;
type Query = unsafe extern "C" fn(Context, i32, *mut Log) -> i32;
#[repr(C)]
struct Log {
    size: i32,
    sensors: [[i32; 2]; 256],
}
#[repr(C)]
#[derive(Clone, Copy)]
struct Adapter {
    size: i32,
    index: i32,
    udid: [u8; 256],
    bus: u32,
    device: u32,
    function: u32,
    vendor: i32,
    names: [u8; 512],
    present: i32,
    exists: i32,
    paths: [u8; 768],
    display: i32,
}
struct Amd {
    _lib: Library,
    ctx: Context,
    destroy: Destroy,
    query: Query,
    devices: Vec<Adapter>,
}
impl Drop for Amd {
    fn drop(&mut self) {
        unsafe {
            (self.destroy)(self.ctx);
        }
    }
}
unsafe extern "C" fn allocate(bytes: i32) -> Context {
    unsafe extern "C" {
        fn malloc(size: usize) -> Context;
    }
    if bytes <= 0 {
        return std::ptr::null_mut();
    }
    unsafe { malloc(bytes as usize) }
}
impl Amd {
    fn open() -> Option<Self> {
        unsafe {
            let lib = Library(LoadLibraryExW(w!("atiadlxx.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?);
            let create = proc!(lib, "ADL2_Main_Control_Create", unsafe extern "C" fn(unsafe extern "C" fn(i32) -> Context, i32, *mut Context) -> i32);
            let destroy = proc!(lib, "ADL2_Main_Control_Destroy", Destroy);
            let count = proc!(lib, "ADL2_Adapter_NumberOfAdapters_Get", unsafe extern "C" fn(Context, *mut i32) -> i32);
            let info = proc!(lib, "ADL2_Adapter_AdapterInfo_Get", unsafe extern "C" fn(Context, *mut Adapter, i32) -> i32);
            let query = proc!(lib, "ADL2_New_QueryPMLogData_Get", Query);
            let mut ctx = std::ptr::null_mut();
            if create(allocate, 1, &mut ctx) != 0 || ctx.is_null() {
                return None;
            }
            let mut a = Self { _lib: lib, ctx, destroy, query, devices: vec![] };
            let mut n = 0;
            if count(ctx, &mut n) != 0 || !(1..=256).contains(&n) {
                return None;
            }
            a.devices.resize(n as usize, std::mem::zeroed());
            (info(ctx, a.devices.as_mut_ptr(), n * size_of::<Adapter>() as i32) == 0).then_some(a)
        }
    }
    fn read(&self, p: Address) -> Option<f32> {
        let a = self.devices.iter().find(|a| (a.bus, a.device, a.function) == (p.BusNumber, p.DeviceNumber, p.FunctionNumber))?;
        let mut log = Log { size: size_of::<Log>() as i32, sensors: [[0; 2]; 256] };
        if unsafe { (self.query)(self.ctx, a.index, &mut log) } != 0 {
            return None;
        }
        // ADL PMLog board power, then ASIC power on older cards.
        [73, 23].into_iter().find_map(|i| {
            let [ok, w] = log.sensors[i];
            (ok == 1 && w > 0).then_some(w as f32)
        })
    }
}
type Init = unsafe extern "C" fn() -> i32;
type Find = unsafe extern "C" fn(*const i8, *mut Context) -> i32;
type Power = unsafe extern "C" fn(Context, *mut u32) -> i32;
struct Nvidia {
    _lib: Library,
    shutdown: Init,
    find: Find,
    power: Power,
}
impl Drop for Nvidia {
    fn drop(&mut self) {
        unsafe {
            (self.shutdown)();
        }
    }
}
impl Nvidia {
    fn open() -> Option<Self> {
        unsafe {
            let lib = Library(LoadLibraryExW(w!("nvml.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?);
            let init = proc!(lib, "nvmlInit_v2", Init);
            let shutdown = proc!(lib, "nvmlShutdown", Init);
            let find = proc!(lib, "nvmlDeviceGetHandleByPciBusId_v2", Find);
            let power = proc!(lib, "nvmlDeviceGetPowerUsage", Power);
            (init() == 0).then(|| Self { _lib: lib, shutdown, find, power })
        }
    }
    fn read(&self, p: Address) -> Option<f32> {
        unsafe {
            let addr = CString::new(format!("0000:{:02x}:{:02x}.{}", p.BusNumber, p.DeviceNumber, p.FunctionNumber)).ok()?;
            let mut dev = std::ptr::null_mut();
            let mut mw = 0;
            ((self.find)(addr.as_ptr(), &mut dev) == 0 && !dev.is_null() && (self.power)(dev, &mut mw) == 0).then_some(mw as f32 / 1000.)
        }
    }
}
