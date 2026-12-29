//! Opt-in GPU background for Glass. Frames never leave the graphics device.
use crate::{Gfx, Shape};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::{Rc, Weak};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Foundation::{Size, TypedEventHandler};
use windows::Graphics::Capture::*;
use windows::Graphics::DirectX::{Direct3D11::IDirect3DDevice, DirectXAlphaMode, DirectXPixelFormat};
use windows::Security::Authorization::AppCapabilityAccess::AppCapabilityAccessStatus;
use windows::Win32::Foundation::{HMODULE, HWND, POINT, RECT};
use windows::Win32::Graphics::Direct2D::{Common::*, *};
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::Dxgi::{Common::DXGI_FORMAT_B8G8R8A8_UNORM, IDXGIDevice, IDXGISurface};
use windows::Win32::Graphics::Gdi::HMONITOR;
use windows::Win32::System::WinRT::{Composition::*, Direct3D11::*, Graphics::Capture::IGraphicsCaptureItemInterop};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::UI::Composition::*;
use windows_numerics::Vector2;

// FrameArrived runs on this dispatcher's thread, including during Windows' modal move loop.
thread_local! {
    static SCREENS: RefCell<HashMap<isize, Weak<Capture>>> = RefCell::default();
}

pub struct Capture {
    format: DirectXPixelFormat,
    pool: Direct3D11CaptureFramePool,
    session: GraphicsCaptureSession,
    surfaces: CompositionGraphicsDevice,
    dc: ID2D1DeviceContext,
    show: isize,
    settings: Cell<Option<isize>>,
    origin: (i32, i32),
    panes: RefCell<Vec<Weak<Pane>>>,
    reveal: Cell<Option<(Visual, Instant, Duration)>>,
    next: Cell<Instant>,
    period: Cell<Duration>,
    pub failed: Cell<bool>,
    pub frames: Cell<u64>,
}

// Hide both Smooth windows from the monitor image to prevent recursive refraction.
fn exclude(h: isize, active: bool) -> Result<()> {
    unsafe { SetWindowDisplayAffinity(HWND(h as _), if active { WDA_EXCLUDEFROMCAPTURE } else { WDA_NONE }) }
}

impl Capture {
    pub fn start(gfx: &Gfx, monitor: isize, origin: (i32, i32), show: isize, settings: Option<isize>, hdr: bool) -> Result<Rc<Self>> {
        unsafe {
            let item: GraphicsCaptureItem = factory::<GraphicsCaptureItem, IGraphicsCaptureItemInterop>()?.CreateForMonitor(HMONITOR(monitor as _))?;
            let mut dev = None;
            D3D11CreateDevice(None, D3D_DRIVER_TYPE_HARDWARE, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT, None, D3D11_SDK_VERSION, Some(&mut dev), None, None)?;
            let dxgi = dev.ok_or_else(Error::empty)?.cast::<IDXGIDevice>()?;
            let device = gfx.factory.CreateDevice(&dxgi)?;
            let dc = device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
            let surfaces = gfx.compositor.cast::<ICompositorInterop>()?.CreateGraphicsDevice(&device)?;
            let winrt = CreateDirect3D11DeviceFromDXGIDevice(&dxgi)?.cast::<IDirect3DDevice>()?;
            // Keep scRGB highlights above 1.0 through capture, distortion and presentation.
            let format = if hdr { DirectXPixelFormat::R16G16B16A16Float } else { DirectXPixelFormat::B8G8R8A8UIntNormalized };
            let pool = Direct3D11CaptureFramePool::Create(&winrt, format, 2, item.Size()?)?;
            let session = pool.CreateCaptureSession(&item)?;
            session.SetIsCursorCaptureEnabled(false)?;
            let cap = Rc::new(Self {
                format,
                pool,
                session,
                surfaces,
                dc,
                show,
                settings: Cell::new(None),
                origin,
                panes: RefCell::new(Vec::new()),
                reveal: Cell::new(None),
                next: Cell::new(Instant::now()),
                period: Cell::new(Duration::ZERO),
                failed: Cell::new(false),
                frames: Cell::new(0),
            });
            exclude(show, true)?;
            cap.settings(settings)?;
            SCREENS.with(|screens| screens.borrow_mut().insert(show, Rc::downgrade(&cap)));
            cap.pool.FrameArrived(&TypedEventHandler::new(move |_, _| {
                let cap = SCREENS.with(|s| s.borrow().get(&show).and_then(Weak::upgrade));
                if let Some(cap) = cap {
                    if let Err(e) = cap.draw() {
                        eprintln!("Glass GPU: {e:?}");
                        cap.failed.set(true);
                    }
                }
                Ok(())
            }))?;
            // A consent dialog must never block the UI. Keep the system border on denial or failure.
            if let Ok(request) = GraphicsCaptureAccess::RequestAccessAsync(GraphicsCaptureAccessKind::Borderless) {
                let session = cap.session.clone();
                let _ = request.when(move |status| {
                    if matches!(status, Ok(AppCapabilityAccessStatus::Allowed)) {
                        let _ = session.SetIsBorderRequired(false);
                    }
                });
            }
            cap.session.StartCapture()?;
            cap.limit(60);
            Ok(cap)
        }
    }

    pub fn border_required(&self) -> Result<bool> {
        self.session.IsBorderRequired()
    }

    pub fn limit(&self, fps: u16) {
        let period = Duration::from_secs_f64(1. / fps.clamp(30, 265) as f64);
        if self.period.replace(period) == period {
            return;
        }
        // Allow for refresh rates that are not a multiple of the requested rate.
        let _ = self.session.SetMinUpdateInterval(crate::glass::span(period / 2));
    }

    pub fn settings(&self, h: Option<isize>) -> Result<()> {
        if let Some(h) = h {
            exclude(h, true).inspect_err(|_| {
                self.failed.set(true);
                let _ = self.session.Close();
            })?;
        }
        self.settings.set(h);
        Ok(())
    }

    pub(crate) fn pane(&self, visual: &SpriteVisual, blur: f32) -> Rc<Pane> {
        let pane = Rc::new(Pane { visual: visual.clone(), shape: Cell::new(None), settings: Cell::new(false), blur, buffer: RefCell::new(None) });
        self.panes.borrow_mut().push(Rc::downgrade(&pane));
        pane
    }

    pub fn reveal_on_frame(&self, root: Visual, fade: Duration) -> Result<()> {
        // The compositor also reveals Start if capture stops or delivers no frames.
        let timeout = Duration::from_millis(200);
        crate::glass::fade(&root, Some(0.01), 1., fade, timeout)?;
        self.reveal.set(Some((root, Instant::now() + timeout, fade)));
        Ok(())
    }

    fn draw(&self) -> Result<()> {
        let Ok(frame) = self.pool.TryGetNextFrame() else { return Ok(()) };
        let now = Instant::now();
        if self.failed.get() || now < self.next.get() {
            return frame.Close();
        }
        let period = self.period.get();
        let next = self.next.get() + period;
        self.next.set(if next <= now { now + period } else { next });
        let result = (|| unsafe {
            let texture: IDXGISurface = frame.Surface()?.cast::<IDirect3DDxgiInterfaceAccess>()?.GetInterface()?;
            let image = self.dc.CreateBitmapFromDxgiSurface(&texture, None)?;
            let Ok(mut panes) = self.panes.try_borrow_mut() else { return Ok(()) };
            panes.retain(|p| p.strong_count() > 0);
            for p in panes.iter().filter_map(Weak::upgrade) {
                p.draw(self, &image)?;
            }
            self.frames.set(self.frames.get() + 1);
            if let Some((root, deadline, fade)) = self.reveal.take() {
                if Instant::now() < deadline {
                    let _ = crate::glass::fade(&root, Some(0.01), 1., fade, Duration::ZERO);
                }
            }
            Ok(())
        })();
        frame.Close()?;
        result
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        SCREENS.with(|s| s.borrow_mut().remove(&self.show));
        let _ = self.session.Close();
        let _ = self.pool.Close();
        let _ = exclude(self.show, false);
        if let Some(h) = self.settings.get() {
            let _ = exclude(h, false);
        }
    }
}

pub(crate) struct Pane {
    visual: SpriteVisual,
    pub shape: Cell<Option<Shape>>,
    pub settings: Cell<bool>,
    blur: f32,
    buffer: RefCell<Option<Buffer>>,
}

impl Pane {
    fn draw(&self, cap: &Capture, image: &ID2D1Bitmap1) -> Result<()> {
        let Some(mut s) = self.shape.get() else { return Ok(()) };
        if s.rect.w < 1. || s.rect.h < 1. {
            return Ok(());
        }
        if self.settings.get() {
            let Some(h) = cap.settings.get() else { return Ok(()) };
            let mut pos = RECT::default();
            unsafe {
                if IsIconic(HWND(h as _)).as_bool() || GetWindowRect(HWND(h as _), &mut pos).is_err() {
                    return Ok(());
                }
            }
            s.rect.x = (pos.left - cap.origin.0) as f32;
            s.rect.y = (pos.top - cap.origin.1) as f32;
        }
        let mut slot = self.buffer.borrow_mut();
        let key = (s.rect.w as u32, s.rect.h as u32, s.radius);
        if slot.as_ref().is_none_or(|b| b.key != key) {
            let buffer = Buffer::new(cap, key, self.blur)?;
            buffer.paint(image, s)?;
            self.visual.SetBrush(&buffer.brush)?;
            *slot = Some(buffer);
            return Ok(());
        }
        slot.as_ref().unwrap().paint(image, s)
    }
}

struct Buffer {
    key: (u32, u32, f32),
    surface: ICompositionDrawingSurfaceInterop,
    brush: CompositionSurfaceBrush,
    translate: ID2D1Effect,
    warp: ID2D1Effect,
}

fn displacement(w: u32, h: u32, r: f32) -> Vec<u8> {
    let (hw, hh) = (w as f32 / 2., h as f32 / 2.);
    let mut data = Vec::with_capacity(w as usize * h as usize * 4);
    let channel = |d: f32| (127.5 + d * 127.5 / r.max(1.)).round() as u8;
    for y in 0..h {
        for x in 0..w {
            let (dx, dy) = crate::refraction::offset(x as f32 + 0.5 - hw, y as f32 + 0.5 - hh, hw, hh, r.min(hw).min(hh));
            data.extend_from_slice(&[0, channel(dy), channel(dx), 255]);
        }
    }
    data
}

impl Buffer {
    fn new(cap: &Capture, key: (u32, u32, f32), sigma: f32) -> Result<Self> {
        let (w, h, r) = key;
        let surface = cap.surfaces.CreateDrawingSurface(Size { Width: w as f32, Height: h as f32 }, cap.format, DirectXAlphaMode::Premultiplied)?;
        let brush = cap.surfaces.Compositor()?.CreateSurfaceBrushWithSurface(&surface)?;
        brush.SetStretch(CompositionStretch::Fill)?;
        unsafe {
            let dc = &cap.dc;
            let data = displacement(w, h, r);
            let props =
                D2D1_BITMAP_PROPERTIES1 { pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED }, dpiX: 96., dpiY: 96., ..Default::default() };
            let map = dc.CreateBitmap(D2D_SIZE_U { width: w, height: h }, Some(data.as_ptr().cast()), w * 4, &props)?;
            let translate = dc.CreateEffect(&CLSID_D2D12DAffineTransform)?;
            let blur = dc.CreateEffect(&CLSID_D2D1GaussianBlur)?;
            blur.SetValue(D2D1_GAUSSIANBLUR_PROP_STANDARD_DEVIATION.0 as u32, D2D1_PROPERTY_TYPE_FLOAT, &sigma.to_ne_bytes())?;
            blur.SetInput(0, &translate.GetOutput()?, true);
            let warp = dc.CreateEffect(&CLSID_D2D1DisplacementMap)?;
            warp.SetInput(0, &blur.GetOutput()?, true);
            warp.SetInput(1, &map, true);
            warp.SetValue(D2D1_DISPLACEMENTMAP_PROP_SCALE.0 as u32, D2D1_PROPERTY_TYPE_FLOAT, &(2. * r).to_ne_bytes())?;
            warp.SetValue(D2D1_DISPLACEMENTMAP_PROP_X_CHANNEL_SELECT.0 as u32, D2D1_PROPERTY_TYPE_ENUM, &D2D1_CHANNEL_SELECTOR_R.0.to_ne_bytes())?;
            warp.SetValue(D2D1_DISPLACEMENTMAP_PROP_Y_CHANNEL_SELECT.0 as u32, D2D1_PROPERTY_TYPE_ENUM, &D2D1_CHANNEL_SELECTOR_G.0.to_ne_bytes())?;
            Ok(Self { key, surface: surface.cast()?, brush, translate, warp })
        }
    }

    fn paint(&self, image: &ID2D1Bitmap1, s: Shape) -> Result<()> {
        unsafe {
            let r = s.rect;
            let m = [1., 0., 0., 1., -r.x, -r.y];
            self.translate.SetValue(D2D1_2DAFFINETRANSFORM_PROP_TRANSFORM_MATRIX.0 as u32, D2D1_PROPERTY_TYPE_MATRIX_3X2, m.map(f32::to_ne_bytes).as_flattened())?;
            let output = self.warp.GetOutput()?;
            let mut at = POINT::default();
            let dc: ID2D1DeviceContext = self.surface.BeginDraw(None, &mut at)?;
            self.translate.SetInput(0, image, true);
            dc.SetDpi(96., 96.);
            dc.DrawImage(
                &output,
                Some(&Vector2 { X: at.x as f32, Y: at.y as f32 }),
                Some(&D2D_RECT_F { left: 0., top: 0., right: r.w, bottom: r.h }),
                D2D1_INTERPOLATION_MODE_LINEAR,
                D2D1_COMPOSITE_MODE_SOURCE_COPY,
            );
            let result = self.surface.EndDraw();
            self.translate.SetInput(0, None::<&ID2D1Image>, true);
            result
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn map_bends_inward_and_leaves_the_middle_undistorted() {
        let map = displacement(100, 60, 24.);
        let at = |x: usize, y: usize| map.as_chunks::<4>().0[y * 100 + x];
        assert_eq!(at(50, 30), [0, 128, 128, 255]);
        assert!(at(0, 30)[2] > 170 && at(99, 30)[2] < 86);
        assert!(at(50, 0)[1] > 170 && at(50, 59)[1] < 86);
    }
}
