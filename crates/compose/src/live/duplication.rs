use super::*;
use windows::System::{DispatcherQueue, DispatcherQueueTimer};
use windows::Win32::Graphics::Dxgi::{Common::DXGI_FORMAT_R16G16B16A16_FLOAT, IDXGIOutput5, IDXGIOutputDuplication, DXGI_ERROR_WAIT_TIMEOUT};

pub(super) struct Desktop {
    output: IDXGIOutputDuplication,
    image: RefCell<Option<ID2D1Bitmap1>>,
    pub(super) timer: DispatcherQueueTimer,
}

impl Desktop {
    pub(super) fn new(device: &ID3D11Device, dxgi: &IDXGIDevice, monitor: HMONITOR, show: isize, hdr: bool) -> Result<Self> {
        let adapter = unsafe { dxgi.GetAdapter()? };
        let mut i = 0;
        let output = loop {
            let display = unsafe { adapter.EnumOutputs(i)? };
            if unsafe { display.GetDesc()? }.Monitor == monitor {
                let formats = [DXGI_FORMAT_R16G16B16A16_FLOAT, DXGI_FORMAT_B8G8R8A8_UNORM];
                let supported = if hdr { &formats[..] } else { &formats[1..] };
                break unsafe { display.cast::<IDXGIOutput5>()?.DuplicateOutput1(device, 0, supported)? };
            }
            i += 1;
        };
        let timer = DispatcherQueue::GetForCurrentThread()?.CreateTimer()?;
        timer.Tick(&TypedEventHandler::new(move |sender: Ref<DispatcherQueueTimer>, _| {
            let cap = SCREENS.with(|screens| screens.borrow().get(&show).and_then(Weak::upgrade));
            if let Some(cap) = cap {
                if let Source::Duplication(d) = &cap.source {
                    if !cap.failed.get() && sender.as_ref() == Some(&d.timer) {
                        if let Err(e) = d.draw(&cap) {
                            eprintln!("Glass DXGI: {e:?}");
                            cap.failed.set(true);
                        }
                    }
                }
            }
            Ok(())
        }))?;
        Ok(Self { output, timer, image: RefCell::new(None) })
    }

    fn idle(&self, cap: &Capture) -> Result<()> {
        if let Some(image) = self.image.borrow().as_ref() {
            cap.paint_panes(image, true)?;
        }
        Ok(())
    }

    fn draw(&self, cap: &Capture) -> Result<()> {
        let mut frame = None;
        let mut info = Default::default();
        unsafe {
            // A static desktop may not produce frames. Never wait on the UI thread.
            match self.output.AcquireNextFrame(0, &mut info, &mut frame) {
                Err(e) if e.code() == DXGI_ERROR_WAIT_TIMEOUT => return self.idle(cap),
                Err(e) => return Err(e),
                Ok(()) => {}
            }
            // Mouse-only updates can precede the first desktop frame with a blank texture.
            if info.LastPresentTime == 0 {
                self.output.ReleaseFrame()?;
                return self.idle(cap);
            }
            // DXGI owns the frame after ReleaseFrame. Keep a GPU copy for moves and style changes on a static desktop.
            let mut slot = self.image.borrow_mut();
            let result = frame.ok_or_else(Error::empty).and_then(|f| {
                let surface = f.cast::<IDXGISurface>()?;
                let props =
                    D2D1_BITMAP_PROPERTIES1 { pixelFormat: D2D1_PIXEL_FORMAT { format: surface.GetDesc()?.Format, alphaMode: D2D1_ALPHA_MODE_IGNORE }, dpiX: 96., dpiY: 96., ..Default::default() };
                let src = cap.dc.CreateBitmapFromDxgiSurface(&surface, Some(&props))?;
                if slot.is_none() {
                    *slot = Some(cap.dc.CreateBitmap(src.GetPixelSize(), None, 0, &props)?);
                }
                slot.as_ref().unwrap().CopyFromBitmap(None, &src, None)
            });
            self.output.ReleaseFrame()?;
            result?;
            cap.paint_panes(slot.as_ref().unwrap(), false)
        }
    }
}
