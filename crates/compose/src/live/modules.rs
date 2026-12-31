//! The module owns its translucent UI. Smooth owns the click-through glass behind it.
//! One compositor target per visible window, sharing this monitor's existing capture.
use super::*;
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Graphics::Gdi::{MonitorFromWindow, MONITOR_DEFAULTTONEAREST};
use windows::UI::Composition::Desktop::DesktopWindowTarget;

const LEASE: Duration = Duration::from_secs(2);
const MAX_WINDOWS: usize = 8;
const REQUEST: PCWSTR = w!("Smooth.Glass.Request.1");
const READY: PCWSTR = w!("Smooth.Glass.Ready.1");

// Smooth Shell packs the popup pivot and animation speed above the blur field.
fn menu_motion(token: usize, shape: Shape) -> Option<(windows_numerics::Vector3, Duration)> {
    let ms = [0, 130, 185, 255][(token >> 29) & 3];
    if ms == 0 {
        return None;
    }
    let x = ((token >> 17) & 63) as f32 / 63.;
    let y = ((token >> 23) & 63) as f32 / 63.;
    Some((windows_numerics::Vector3 { X: shape.rect.w * x, Y: shape.rect.h * y, Z: 0. }, Duration::from_millis(ms)))
}

struct Back(HWND);
impl Drop for Back {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

pub(super) struct Module {
    front: HWND,
    pid: u32,
    token: usize,
    back: Back,
    _target: DesktopWindowTarget,
    pane: Rc<Pane>,
    opened: Instant,
    last: Instant,
}

fn bounds(r: RECT, token: usize, origin: (i32, i32)) -> Option<Shape> {
    let (w, h) = (r.right.checked_sub(r.left)?, r.bottom.checked_sub(r.top)?);
    let radius = (token & 255) as f32;
    if !(32..=4096).contains(&w) || !(32..=4096).contains(&h) || w * h > 6_000_000 || radius < 1. {
        return None;
    }
    Some(Shape { rect: smooth_shapes::rect((r.left - origin.0) as f32, (r.top - origin.1) as f32, w as f32, h as f32), radius })
}

fn opted_in(front: HWND, token: usize) -> bool {
    unsafe { token != 0 && GetPropW(front, REQUEST).0 as usize == token && IsWindowVisible(front).as_bool() && !IsIconic(front).as_bool() }
}

impl Module {
    fn new(cap: &Capture, front: HWND, pid: u32, token: usize, blur: f32, shape: Shape) -> Result<Self> {
        unsafe {
            let back = Back(CreateWindowExW(
                WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP,
                w!("Static"),
                None,
                WS_POPUP,
                0,
                0,
                1,
                1,
                None,
                None,
                None,
                None,
            )?);
            SetLayeredWindowAttributes(back.0, Default::default(), 255, LWA_ALPHA)?;
            if !cap.recording() {
                exclude(back.0 .0 as isize, true)?;
            }
            // The magnifier can ignore a hidden HWND when it builds its filter.
            // Give the empty target its final Z position before the first sample.
            SetWindowPos(
                back.0,
                Some(front),
                shape.rect.x as i32 + cap.origin.0,
                shape.rect.y as i32 + cap.origin.1,
                shape.rect.w as i32,
                shape.rect.h as i32,
                SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW,
            )?;
            let c = cap.surfaces.Compositor()?;
            let target = c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(back.0, false)?;
            let sprite = c.CreateSpriteVisual()?;
            let size = Vector2 { X: shape.rect.w, Y: shape.rect.h };
            sprite.SetSize(size)?;
            if menu_motion(token, shape).is_some() {
                sprite.SetOpacity(0.)?;
            }
            let clip = c.CreateRoundedRectangleGeometry()?;
            clip.SetSize(size)?;
            clip.SetCornerRadius(Vector2 { X: shape.radius, Y: shape.radius })?;
            sprite.SetClip(&c.CreateGeometricClipWithGeometry(&clip)?)?;
            target.SetRoot(&sprite)?;
            let pane = cap.pane(&sprite, blur);
            pane.shape.set(Some(shape));
            let opened = Instant::now();
            Ok(Self { front, pid, token, back, _target: target, pane, opened, last: opened })
        }
    }

    fn place(&mut self, r: RECT, shape: Shape) -> Result<()> {
        self.last = Instant::now();
        let moved = self.pane.shape.replace(Some(shape)) != Some(shape);
        if self.pane.buffer.borrow().is_none() {
            return Ok(());
        }
        unsafe {
            let h = self.back.0;
            if moved || !IsWindowVisible(h).as_bool() || GetWindow(self.front, GW_HWNDNEXT).ok() != Some(h) {
                SetWindowPos(h, Some(self.front), r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW)?;
            }
            if GetPropW(h, READY).0 != self.front.0 {
                let sprite = &self.pane.visual;
                if let Some((origin, time)) = menu_motion(self.token, shape) {
                    if self.last.duration_since(self.opened) < Duration::from_millis(75) {
                        sprite.SetCenterPoint(origin)?;
                        crate::glass::zoom(sprite, Some(0.78), 1., time)?;
                        crate::glass::fade(sprite, Some(0.), 1., time / 2, Duration::ZERO)?;
                    } else {
                        sprite.SetOpacity(1.)?;
                    }
                }
                SetPropW(h, READY, Some(HANDLE(self.front.0)))?;
            }
        }
        Ok(())
    }
}

impl Capture {
    pub fn module_count(&self) -> usize {
        self.modules.borrow().iter().filter(|m| m.pane.buffer.borrow().is_some()).count()
    }

    pub fn module(&self, id: isize, monitor: isize, default_blur: f32, allowed: impl FnOnce(u32) -> bool) {
        let front = HWND(id as _);
        if front.is_invalid() {
            return;
        }
        let Ok(mut modules) = self.modules.try_borrow_mut() else { return };
        let mut r = RECT::default();
        let mut pid = 0;
        let token = unsafe { GetPropW(front, REQUEST).0 as usize };
        let mode = (token >> 8) & 3;
        let active = opted_in(front, token)
            && mode == if self.recording() { 2 } else { 1 }
            && unsafe { MonitorFromWindow(front, MONITOR_DEFAULTTONEAREST).0 as isize == monitor && GetWindowThreadProcessId(front, Some(&mut pid)) != 0 && GetWindowRect(front, &mut r).is_ok() };
        let Some(shape) = bounds(r, token, self.origin).filter(|_| active) else {
            modules.retain(|m| m.front != front);
            return;
        };
        let sigma = (token >> 10) & 127;
        let blur = if sigma == 0 { default_blur } else { (sigma - 1) as f32 * 0.25 };
        if let Some(i) = modules.iter().position(|m| m.front == front) {
            let m = &mut modules[i];
            if m.pid == pid && m.token == token && m.pane.blur == blur && m.pane.shape.get().is_some_and(|s| s.rect.w == shape.rect.w && s.rect.h == shape.rect.h) {
                if m.place(r, shape).is_err() {
                    modules.remove(i);
                }
                return;
            }
            modules.remove(i);
        }
        if modules.len() < MAX_WINDOWS && allowed(pid) {
            if let Ok(module) = Module::new(self, front, pid, token, blur, shape) {
                modules.push(module);
                if let Source::Filtered(worker) = &self.source {
                    worker.thread.thread().unpark();
                }
            }
        }
    }

    pub fn expire_modules(&self, now: Instant) -> Option<Instant> {
        let mut modules = self.modules.borrow_mut();
        modules.retain(|m| now < m.last + LEASE && opted_in(m.front, m.token));
        modules.iter().map(|m| m.last + LEASE).min()
    }

    pub(super) fn module_exclusions(&self, out: &mut Vec<isize>) {
        for m in self.modules.borrow().iter() {
            out.extend([m.front.0 as isize, m.back.0 .0 as isize]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn popup_motion_keeps_the_clicked_edge_and_ignores_ordinary_windows() {
        let shape = Shape { rect: smooth_shapes::rect(30., 20., 280., 450.), radius: 17. };
        let base = 17 | (1 << 8) | (101 << 10);
        assert!(menu_motion(base, shape).is_none());
        let (p, time) = menu_motion(base | (63 << 17) | (63 << 23) | (2 << 29), shape).unwrap();
        assert_eq!((p.X, p.Y, time.as_millis()), (280., 450., 185));
        let (p, _) = menu_motion(base | (1 << 29), shape).unwrap();
        assert_eq!((p.X, p.Y), (0., 0.));
    }

    #[test]
    fn bounds_are_monitor_local_and_bounded() {
        let r = RECT { left: -1600, top: 50, right: -800, bottom: 650 };
        let shape = bounds(r, 26 | 1 << 8, (-1920, 0)).unwrap();
        assert_eq!(shape.rect, smooth_shapes::rect(320., 50., 800., 600.));
        assert_eq!(shape.radius, 26.);
        assert!(bounds(RECT { right: 9000, ..r }, 26, (0, 0)).is_none());
        assert!(bounds(RECT::default(), 26, (0, 0)).is_none());
    }
}
