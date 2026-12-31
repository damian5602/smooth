//! One screen: its two windows, the islands and whatever is open above them.
use crate::clips::Flight;
use crate::layout;
use crate::state::*;
use crate::surface::{px, Cx, Place, Surface};
use crate::ui::{Ctx, Spot};
use crate::views;
use crate::win;
use smooth_compose::parts::{Frame, Lens};
use smooth_compose::play::{Away, Carrier, Held, Touch};
use smooth_compose::{Backdrop, Bitmap, Gfx, GlassStyle, Layer, Thumbs};
use smooth_core::config::{Edge, Island};
use smooth_core::{rect, Rect};
use smooth_motion::Motion;
use smooth_platform::taskbar::Strip;
use smooth_platform::util::Monitor;
use smooth_platform::wins::Landing;
use std::rc::Rc;
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::*;

/// Something open on a screen.
#[derive(Clone, Debug, PartialEq)]
pub struct Panel {
    pub what: What,
    pub monitor: isize,
    /// What it belongs to: an island, a button, the point of a click.
    pub from: Rect,
}

/// A window taken from the bar by its picture, on its way to another place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cargo {
    pub win: isize,
    /// The pointer, on the desktop, and where on the picture it holds it, in units of the interface.
    pub at: (i32, i32),
    pub grip: (f32, f32),
    /// The part of the desktop where letting go puts it back.
    pub home: Rect,
    /// Where it goes when it is let go now, if anywhere.
    pub to: Option<Landing>,
}

/// Which island a panel grows out of, if it does.
pub fn grows_from(st: &State, w: &What) -> Option<Island> {
    if st.cfg.bar.floating_panels {
        None
    } else if *w == What::Widget(Island::Batteries) && !st.cfg.bar.order.contains(&Island::Batteries) {
        Some(Island::Status)
    } else {
        panel_owner(w)
    }
}

/// The island that normally expands, even when the panel is set to float.
pub fn panel_owner(w: &What) -> Option<Island> {
    match w.bar_target() {
        What::Home | What::Code | What::Clips | What::Shot => Some(Island::Pill),
        What::Start => Some(Island::Apps),
        What::Quick(_) | What::Weather | What::Calendar => Some(Island::Status),
        // Keep the app buttons accessible while the overflow list is open.
        What::Widget(i) if *i != Island::Apps => Some(*i),
        _ => None,
    }
}
pub fn in_the_middle(w: &What) -> bool {
    matches!(w, What::Welcome(_) | What::Switcher)
}

/// How much of the bar a screen shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Here,
    /// Only the pill, because it has something to say.
    Pill,
    /// Nothing of it, but there is a panel in the middle of the screen.
    Panel,
    /// Nothing at all, and the window is gone too.
    Gone,
}

/// What decides about that.
#[derive(Clone, Copy, Debug, Default)]
pub struct Scene {
    /// The bar is not wanted right now.
    pub away: bool,
    /// The pointer called it back.
    pub revealed: bool,
    /// Something belonging to the bar is open.
    pub used: bool,
    pub middle: bool,
    pub news: bool,
}
impl Side {
    pub fn of(s: Scene) -> Side {
        match s {
            _ if !s.away || s.revealed || s.used => Side::Here,
            _ if s.news => Side::Pill,
            _ if s.middle => Side::Panel,
            _ => Side::Gone,
        }
    }
    fn needs_capture(self, game: bool, settings: bool) -> bool {
        if game {
            self == Side::Pill
        } else {
            settings || self != Side::Gone
        }
    }
    pub fn shows(self, i: Island) -> bool {
        match self {
            Side::Here => true,
            Side::Pill => i == Island::Pill,
            Side::Panel | Side::Gone => false,
        }
    }
}

#[derive(Default, Clone)]
pub struct Shown {
    pub panel: Option<Panel>,
    pub settings: Option<Panel>,
    pub passive_settings: bool,
    pub menu: Option<Panel>,
    pub tip: Option<Panel>,
    /// The colour preview outlives hover and the bar itself.
    pub picker: Option<Panel>,
    /// An island under the pointer while it is being dragged, and its left `x`.
    pub held: Option<(Island, f32)>,
    pub cargo: Option<Cargo>,
}

/// The layers of a screen, from the top.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Slot {
    Menu,
    Sheet,
    Settings,
    Pop,
    Bar(Island),
}

struct SettingsWindow {
    hwnd: isize,
    _target: DesktopWindowTarget,
}

impl Drop for SettingsWindow {
    fn drop(&mut self) {
        crate::uia::forget(self.hwnd);
        win::destroy(self.hwnd);
    }
}

pub struct Overlay {
    pub m: Monitor,
    pub scale: f32,
    pub ctx: Ctx,
    pub show: isize,
    pub input: isize,
    pub input_bounds: (i32, i32, i32, i32),
    gfx: Rc<Gfx>,
    _target: DesktopWindowTarget,
    /// The islands, and what opens above them.
    bars: ContainerVisual,
    panels: ContainerVisual,
    touch: Touch,
    style: GlassStyle,
    capture_retry: Option<(bool, Instant)>,
    recording_thread: Option<Rc<std::thread::JoinHandle<()>>>,
    pub start_from_game: bool,
    pub hdr: bool,
    wall: Option<Layer>,
    lens: Lens,
    thumbs: Thumbs,
    thumbs_at: Option<Instant>,
    thumbs_for: Vec<(isize, Rect)>,
    strip: Option<Strip>,
    strip_at: Option<Instant>,
    pub bar: Vec<(Island, Surface)>,
    /// What takes each of them over the edge and back.
    carriers: Vec<(Island, Carrier)>,
    pop: Option<Surface>,
    sheet: Option<Surface>,
    settings: Option<Surface>,
    window: Option<SettingsWindow>,
    menu: Option<Surface>,
    tip: Option<Surface>,
    /// The picture under the pointer, and the outline and the shade of the place the window goes to.
    cargo: Option<Surface>,
    target: Option<[Frame; 2]>,
    leaving: Vec<(Surface, Option<Carrier>)>,
    /// Drag previews fading out after a drop, and when to remove them.
    fading_drags: Vec<(ContainerVisual, Instant)>,
    /// Only one screenshot can own the pill. Fading clipboard drags are independent.
    shot_flight: Option<ContainerVisual>,
    /// What is being dragged out of the stash.
    held: Option<Held>,
    region: Vec<(i32, i32, i32, i32, i32)>,
    pub side: Side,
    /// A lone pill is centred horizontally along the edge.
    alone: bool,
    /// What was out of sight goes to its new place unseen.
    unseen: bool,
    /// Something is full screen here, and the edge belongs to it.
    kept_off: bool,
    hide_at: Option<Instant>,
}

impl Overlay {
    pub fn new(gfx: &Rc<Gfx>, st: &State, m: &Monitor) -> Result<Overlay> {
        let (show, input) = win::pair(m.x, m.y, m.w, m.h)?;
        Self::inside(gfx, st, m, show, input).inspect_err(|_| {
            win::destroy(input);
            win::destroy(show);
        })
    }
    fn inside(gfx: &Rc<Gfx>, st: &State, m: &Monitor, show: isize, input: isize) -> Result<Overlay> {
        let scale = m.scale * st.cfg.general.size.factor();
        let c = &gfx.compositor;
        // Not the topmost layer: live pictures of windows go above it.
        let target = unsafe { c.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(smooth_platform::util::hwnd(show), false)? };
        let root = c.CreateContainerVisual()?;
        target.SetRoot(&root)?;
        let (bars, panels) = (c.CreateContainerVisual()?, c.CreateContainerVisual()?);
        let glow = st.pal.accent;
        let touch = Touch::new(gfx, (620.0 * scale, 150.0 * scale), glow.alpha(0.55))?;
        root.Children()?.InsertAtTop(&touch.visual)?;
        root.Children()?.InsertAtTop(&bars)?;
        root.Children()?.InsertAtTop(&panels)?;
        let o = Overlay {
            ctx: Ctx { apps: 0, monitor: m.id, w: m.w as f32 / scale, h: m.h as f32 / scale },
            m: m.clone(),
            scale,
            show,
            input,
            input_bounds: (0, 0, 1, 1),
            gfx: gfx.clone(),
            _target: target,
            bars,
            panels,
            touch,
            capture_retry: None,
            recording_thread: None,
            start_from_game: false,
            hdr: smooth_platform::power::hdr_active(&m.name),
            style: GlassStyle::new(gfx, Backdrop::Solid, scale, Self::shadow(st))?,
            wall: None,
            lens: Lens::new(gfx)?,
            thumbs: Thumbs::new(show),
            thumbs_at: None,
            thumbs_for: vec![],
            strip: None,
            strip_at: None,
            bar: vec![],
            carriers: vec![],
            pop: None,
            sheet: None,
            settings: None,
            window: None,
            menu: None,
            tip: None,
            cargo: None,
            target: None,
            leaving: vec![],
            fading_drags: vec![],
            shot_flight: None,
            held: None,
            region: vec![],
            side: Side::Here,
            alone: false,
            unseen: false,
            kept_off: false,
            hide_at: None,
        };
        win::visible(show, true);
        win::visible(input, true);
        Ok(o)
    }
    fn shadow(st: &State) -> f32 {
        if st.pal.dark {
            1.0
        } else {
            0.55
        }
    }
    /// Pixels of the window as units of the interface.
    pub fn point(&self, x: i32, y: i32) -> (f32, f32) {
        (x as f32 / self.scale, y as f32 / self.scale)
    }
    /// Pixels of the desktop as units of the interface on this screen.
    pub fn desktop_point(&self, sx: i32, sy: i32) -> (f32, f32) {
        self.point(sx - self.m.x, sy - self.m.y)
    }

    /// Glass made of a blurred picture of the wallpaper; `None` for live blur or a plain colour.
    pub fn restyle(&mut self, st: &State, motion: Motion, solid: bool, wall: Option<&Rc<Bitmap>>) -> Result<()> {
        self.wall = None;
        let backdrop = match wall {
            _ if solid => Backdrop::Solid,
            Some(b) if st.cfg.look.glass_theme => Backdrop::Liquid { wall: b.clone(), screen: rect(0., 0., self.m.w as f32, self.m.h as f32) },
            Some(b) => {
                let l = self.gfx.layer()?;
                l.paint(b.w as f32, b.h as f32, 1.0, |p| p.image(b, p.area(), 0.0, 1.0))?;
                l.stretch()?;
                let brush = l.brush().cast()?;
                self.wall = Some(l);
                Backdrop::Wallpaper(brush)
            }
            None => Backdrop::Live,
        };
        let mut style = GlassStyle::new(&self.gfx, backdrop, self.scale, Self::shadow(st))?;
        style.capture = self.style.capture.take();
        self.style = style;
        // Keep small slider changes visible even at the low end.
        let blur = st.cfg.look.blur as f32;
        self.style.blur = blur * if st.cfg.look.glass_theme { 0.25 } else { 0.35 } * self.scale;
        self.redo(st, motion)
    }

    fn redo(&mut self, st: &State, motion: Motion) -> Result<()> {
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        for s in self.bar.iter_mut().map(|b| &mut b.1).chain([&mut self.pop, &mut self.sheet, &mut self.settings, &mut self.menu, &mut self.tip, &mut self.cargo].into_iter().flatten()) {
            s.redo(&cx, &self.style)?;
        }
        self.target = None;
        Ok(())
    }

    pub fn check_hdr(&mut self) -> bool {
        let hdr = smooth_platform::power::hdr_active(&self.m.name);
        if self.hdr == hdr {
            return false;
        }
        self.hdr = hdr;
        self.reset_capture();
        true
    }

    pub fn glass_border_required(&self) -> Option<bool> {
        self.style.capture.as_ref()?.border_required().ok()
    }

    pub fn glass_frames(&self) -> Option<u64> {
        self.style.capture.as_ref().map(|c| c.frames.get())
    }

    pub fn glass_mode(&self) -> Option<isize> {
        self.style.capture.as_ref().map(|cap| if cap.recording() { 2 } else { 1 })
    }

    pub fn glass_module_count(&self) -> usize {
        self.style.capture.as_ref().map_or(0, |cap| cap.module_count())
    }

    pub fn glass_islands(&self) -> usize {
        self.bar.iter().filter(|(_, s)| s.glass.live_ready()).count()
    }

    pub fn module_glass(&self, h: isize) {
        if let Some(cap) = &self.style.capture {
            cap.module(h, self.m.id, self.style.blur, smooth_platform::shell_modules::visual);
        }
    }

    pub fn capture_deadline(&self) -> Option<Instant> {
        self.capture_retry.map(|(_, at)| at).or_else(|| self.style.capture.as_ref().map(|c| c.deadline()))
    }

    pub fn reset_capture(&mut self) {
        self.capture_retry = None;
        self.style.capture = None;
    }

    pub fn sync_capture(&mut self, st: &State, motion: Motion, visible: bool, settings: bool) -> Result<()> {
        let look = &st.cfg.look;
        let game = st.game_monitor == Some(self.m.id);
        let changed = self.style.hdr_game != (game && self.hdr);
        self.style.hdr_game = game && self.hdr;
        let active = visible
            && self.side.needs_capture(game, settings)
            && st.look.transparency
            && look.glass_theme
            && look.live_refraction
            && look.glass == smooth_core::config::Glass::Live
            && smooth_platform::util::win11();
        let now = Instant::now();
        if !active || self.capture_retry.is_some_and(|(mode, at)| mode != look.recording_glass || at <= now) {
            self.capture_retry = None;
        }
        let mut changed = changed;
        if let Some(cap) = &self.style.capture {
            let switch = cap.recording() != look.recording_glass;
            if active && !switch && (cap.failed.get() || cap.deadline() <= now) {
                self.capture_retry = Some((look.recording_glass, now + Duration::from_secs(2)));
            }
            if switch {
                // Drop the old session and its display exclusions before registering a replacement.
                self.style.capture = None;
                changed = true;
            } else {
                cap.limit(look.glass_fps);
            }
        }
        let wanted = active && self.capture_retry.is_none();
        if wanted == self.style.capture.is_some() {
            return if changed { self.redo(st, motion) } else { Ok(()) };
        }
        if wanted {
            // Starting WGC while Magnification is releasing a moved window can block the UI.
            if self.recording_thread.as_ref().is_some_and(|thread| !thread.is_finished()) {
                self.capture_retry = Some((look.recording_glass, now + Duration::from_millis(16)));
                return if changed { self.redo(st, motion) } else { Ok(()) };
            }
            let capture = match smooth_compose::live::Capture::start(&self.gfx, self.m.id, (self.m.x, self.m.y), self.show, self.settings_hwnd(), self.hdr, look.recording_glass) {
                Ok(cap) => cap,
                Err(err) => {
                    eprintln!("Glass capture startup: {err:?}");
                    self.capture_retry = Some((look.recording_glass, now + Duration::from_secs(5)));
                    return self.redo(st, motion);
                }
            };
            capture.limit(look.glass_fps);
            if game && !motion.reduced {
                capture.reveal_on_frame(self._target.Root()?, motion.content_out())?;
            }
            self.recording_thread = capture.recording_thread();
            self.style.capture = Some(capture);
        } else {
            self.style.capture = None;
        }
        self.redo(st, motion)
    }

    /// Keep maximised windows off the bar.
    pub fn reserve(&mut self, st: &State, on: bool) {
        if !on {
            self.strip = None;
            self.strip_at = None;
            return;
        }
        let height = (layout::STRIP * self.scale).round() as i32;
        self.strip.get_or_insert_with(|| Strip::new(self.show, win::STRIP)).set(&self.m, st.cfg.bar.edge == Edge::Top, height);
        self.strip_at = Some(Instant::now());
    }
    /// Re-apply the reserved strip if Explorer dropped it from this screen's work area.
    pub fn check_strip(&mut self, st: &State) {
        if self.strip.is_none() || self.strip_at.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
            return;
        }
        let height = (layout::STRIP * self.scale).round() as i32;
        let top = st.cfg.bar.edge == Edge::Top;
        if smooth_platform::taskbar::work_area(self.m.id).is_some_and(|w| smooth_platform::taskbar::strip_uncovered(w, &self.m, top, height)) {
            self.reserve(st, true);
        }
    }
    /// The part of the monitor the bar needs, down to the edge: `left, top, right, bottom`.
    pub fn area(&self, st: &State) -> (i32, i32, i32, i32) {
        let (m, h) = (&self.m, ((layout::STRIP + 4.0 - layout::MARGIN) * self.scale).round() as i32);
        match st.cfg.bar.edge {
            Edge::Bottom => (m.x, m.y + m.h - h, m.x + m.w, m.y + m.h),
            Edge::Top => (m.x, m.y, m.x + m.w, m.y + h),
        }
    }
    pub fn forget_strip(&mut self) {
        self.strip = None;
        self.strip_at = None;
    }

    pub fn settings_hwnd(&self) -> Option<isize> {
        self.window.as_ref().map(|w| w.hwnd)
    }

    pub fn input_for(&self, slot: Slot) -> isize {
        if slot == Slot::Settings {
            self.settings_hwnd().unwrap_or(self.input)
        } else {
            self.input
        }
    }

    pub fn settings_moved(&mut self, x: i32, y: i32) {
        let origin = self.desktop_point(x, y);
        if let Some(s) = &mut self.settings {
            (s.rect.x, s.rect.y) = origin;
        }
    }

    fn at_bottom(&self, st: &State, island: Island) -> bool {
        if island == Island::Pill && st.notch_on(self.m.id) {
            return false;
        }
        st.cfg.bar.edge == Edge::Bottom || (self.alone && island == Island::Pill && st.game_monitor == Some(self.m.id))
    }

    /// Bring everything on this screen in line with the state.
    pub fn refresh(&mut self, st: &State, motion: Motion, shown: &Shown, dirty: u32) -> Result<()> {
        let sh = self.gfx.shared.clone();
        let mine = |p: &Option<Panel>| p.clone().filter(|p| p.monitor == self.m.id);
        let (panel, menu, tip) = (mine(&shown.panel), mine(&shown.menu), mine(&shown.picker).or_else(|| mine(&shown.tip)));
        // On a screen where its island is left out, a panel floats.
        let owner = |w: &What| grows_from(st, w).filter(|o| st.islands_on(self.m.id).any(|i| i == *o));
        let grown = panel.as_ref().and_then(|p| Some((owner(&p.what)?, views::size(st, &sh, self.ctx, &p.what))));
        let mut places = layout::islands(st, &sh, &mut self.ctx, grown);
        // Adding a pin changes the width of the whole bar. Keep the switches under the pointer.
        if matches!(panel.as_ref().map(|p| &p.what), Some(What::Quick(Quick::Tray))) {
            let old = self.surface(Slot::Bar(Island::Status)).filter(|s| s.what == What::Quick(Quick::Tray));
            if let (Some(old), Some((_, new))) = (old, places.iter().find(|p| p.0 == Island::Status)) {
                let dx = old.rect.x - new.x;
                places.retain_mut(|(i, r)| {
                    if *i == Island::Pill && st.notch_on(self.m.id) {
                        return true;
                    }
                    r.x += dx;
                    *i == Island::Status || (r.x >= layout::MARGIN && r.right() <= self.ctx.w - layout::MARGIN)
                });
            }
        }
        if self.alone {
            if let Some(p) = places.iter_mut().find(|p| p.0 == Island::Pill) {
                p.1.x = ((self.ctx.w - p.1.w) / 2.0).round();
                if self.at_bottom(st, Island::Pill) {
                    p.1.y = self.ctx.h - layout::MARGIN - p.1.h;
                }
            }
        }
        if let Some((i, x)) = shown.held {
            if let Some(p) = places.iter_mut().find(|p| p.0 == i) {
                p.1.x = x;
            }
        }
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        let size = (self.m.w as f32, self.m.h as f32);
        let first = self.bar.is_empty();
        let unseen = std::mem::take(&mut self.unseen);

        let mut old = std::mem::take(&mut self.bar);
        for (i, r) in &places {
            let edge = if self.at_bottom(st, *i) { (0.5, 1.0) } else { (0.5, 0.0) };
            let what = panel.as_ref().map(|p| &p.what).filter(|_| grown.is_some_and(|(owner, _)| owner == *i)).cloned().unwrap_or(What::Island(*i));
            let s = match old.iter().position(|b| b.0 == *i) {
                Some(k) => {
                    let (_, mut s) = old.remove(k);
                    let changed_edge = s.glass.anchor() != edge;
                    if changed_edge {
                        s.glass.set_anchor(edge.0, edge.1)?;
                    }
                    let held = shown.held.is_some_and(|h| h.0 == *i);
                    let opens = matches!(s.what, What::Island(_)) && !matches!(what, What::Island(_));
                    // Growing swings a little, going back does not.
                    let spring = match panel {
                        _ if held || unseen || changed_edge => None,
                        None if r.w <= s.rect.w && r.h <= s.rect.h => motion.retreat(),
                        _ => motion.panel(),
                    };
                    let notch = *i == Island::Pill && st.notch_on(self.m.id) && matches!(what, What::Island(_));
                    if notch && !st.cfg.bar.notch_motion {
                        s.update(&Cx { motion: Motion { reduced: true, ..motion }, ..cx }, &what, *r, dirty, None)?;
                    } else {
                        s.update(&cx, &what, *r, dirty, spring)?;
                    }
                    if opens || held {
                        s.glass.lift(0.0, motion.feedback())?;
                        // Panels lie above the other islands.
                        if let Some((_, c)) = self.carriers.iter().find(|c| c.0 == *i) {
                            self.bars.Children()?.Remove(&c.visual)?;
                            self.bars.Children()?.InsertAtTop(&c.visual)?;
                        }
                    }
                    if what == What::Island(Island::Apps) {
                        s.page.turn(&cx, panel.as_ref().is_some_and(|p| p.what == What::Start))?;
                    }
                    s
                }
                None => {
                    let s = Surface::new(&cx, &self.style, size, &what, *r, edge)?;
                    let c = Carrier::new(&self.gfx, &s.glass)?;
                    self.bars.Children()?.InsertAtTop(&c.visual)?;
                    if first || !self.side.shows(*i) {
                        c.stow()?;
                        s.glass.show()?;
                    } else {
                        s.glass.pop_in(px(*r, self.scale).center_point(), motion.popover())?;
                    }
                    self.carriers.push((*i, c));
                    s
                }
            };
            if *i == Island::Pill {
                // A panel reuses the pill's glass but keeps its own shadow.
                let visible = match what {
                    What::Island(_) if st.notch_closed(self.m.id) => st.cfg.bar.drop_shadow,
                    What::Island(_) => st.cfg.bar.pill_shadow,
                    _ => true,
                };
                s.glass.set_shadow(visible)?;
            }
            self.bar.push((*i, s));
        }
        for (i, s) in old {
            s.glass.pop_out(motion.popover())?;
            let c = self.carriers.iter().position(|c| c.0 == i).map(|k| self.carriers.remove(k).1);
            self.leaving.push((s, c));
        }

        if first {
            self.carry(st, motion, None, |i| self.side.shows(i).then_some(true));
        }
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };

        match (mine(&shown.settings), &mut self.settings) {
            (Some(p), Some(s)) => s.update(&cx, &p.what, s.rect, dirty, None)?,
            (Some(p), None) => {
                let r = layout::middle(cx.ctx, views::size(st, &sh, cx.ctx, &p.what));
                let b = px(r, self.scale);
                let title = format!("{} · {}", smooth_core::APP, views::title(st, &p.what));
                let s = Surface::new(&cx, &self.style, (b.w, b.h), &p.what, r, (0.5, 0.5))?;
                // The window ends at the panel bounds. A clipped shadow darkens the rounded corners.
                s.glass.set_shadow(false)?;
                let h = win::settings(&title, self.m.x + b.x as i32, self.m.y + b.y as i32, b.w.ceil() as i32, b.h.ceil() as i32, self.scale)?;
                let target = unsafe { self.gfx.compositor.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(smooth_platform::util::hwnd(h), false) }.inspect_err(|_| win::destroy(h))?;
                let window = SettingsWindow { hwnd: h, _target: target };
                window._target.SetRoot(&s.glass.root)?;
                s.glass.show()?;
                if let Some(capture) = &self.style.capture {
                    // A failed exclusion stops capture before the window becomes visible.
                    let _ = capture.settings(Some(h));
                }
                self.settings = Some(s);
                self.window = Some(window);
                win::visible(h, true);
                if !shown.passive_settings {
                    win::focus(h);
                }
            }
            (None, _) => {
                if let Some(cap) = &self.style.capture {
                    cap.settings(None)?;
                }
                self.settings = None;
                self.window = None;
            }
        }

        // What floats: at most one popover, one sheet, one menu, one tooltip.
        let floating = |p: &Option<Panel>, sheet: bool| p.clone().filter(|p| grown.is_none() && in_the_middle(&p.what) == sheet);
        let apps = places.iter().find(|i| i.0 == Island::Apps && st.cfg.bar.magnify).map(|i| i.1);
        let rect_of = |p: &Panel| {
            let s = views::size(st, &sh, cx.ctx, &p.what);
            match &p.what {
                w if in_the_middle(w) => layout::middle(cx.ctx, s),
                What::Menu(_) => layout::at(st, cx.ctx, p.from.x, p.from.y, s),
                // Magnified apps reach above the bar.
                What::Tip(_) => layout::above(st, cx.ctx, p.from, s, if apps.is_some_and(|a| a.contains(p.from.cx(), p.from.cy())) { 19.0 } else { 9.0 }),
                w if st.cfg.bar.floating_panels && panel_owner(w).is_some() => layout::popover(st, cx.ctx, p.from, s),
                _ => layout::above(st, cx.ctx, p.from, s, 10.0),
            }
        };
        let bottom = st.cfg.bar.edge == Edge::Bottom;
        let edge = if bottom { (0.5, 1.0) } else { (0.5, 0.0) };
        let slots = [(&mut self.pop, floating(&panel, false), edge), (&mut self.sheet, floating(&panel, true), (0.5, 0.5)), (&mut self.menu, menu, (0.0, 0.0)), (&mut self.tip, tip, edge)];
        for (slot, want, anchor) in slots {
            match (slot.as_mut(), want) {
                (Some(s), Some(p)) => {
                    let r = rect_of(&p);
                    let jump = (shown.picker.is_some() && matches!(p.what, What::Tip(_))) || (matches!(p.what, What::Menu(_)) && s.what != p.what);
                    // From one app to the next the pointer is waiting for the pictures.
                    let quick = s.what == p.what || matches!((&s.what, &p.what), (What::Windows(_), What::Windows(_)));
                    s.update(&cx, &p.what, r, dirty, if jump { None } else { motion.follow().filter(|_| quick).or(motion.panel()) })?;
                }
                (None, Some(p)) => {
                    let r = rect_of(&p);
                    let s = Surface::new(&cx, &self.style, size, &p.what, r, anchor)?;
                    self.panels.Children()?.InsertAtTop(&s.glass.root)?;
                    let at = match &p.what {
                        What::Menu(_) => (p.from.x, p.from.y),
                        _ if anchor == (0.5, 0.5) => (r.cx(), r.cy()),
                        _ => (p.from.cx(), if bottom { r.bottom() } else { r.y }),
                    };
                    let time = if p.what == What::Switcher { motion.popover().mul_f32(0.6) } else { motion.popover() };
                    if shown.picker.is_none() || !matches!(p.what, What::Tip(_)) {
                        s.glass.pop_in((at.0 * self.scale, at.1 * self.scale), time)?;
                    }
                    *slot = Some(s);
                }
                (Some(_), None) => {
                    let s = slot.take().unwrap();
                    s.glass.pop_out(motion.popover().mul_f32(0.8))?;
                    self.leaving.push((s, None));
                }
                (None, None) => {}
            }
        }
        self.haul(st, motion, shown.cargo.as_ref(), dirty)?;
        if self.cargo.is_none() {
            self.pictures(motion);
        }
        self.mask(st);
        if std::mem::take(&mut self.start_from_game) && panel.is_some_and(|p| p.what == What::Start) && matches!(self.style.backdrop, Backdrop::Live) && !motion.reduced {
            let root = self._target.Root()?;
            if let Some(capture) = &self.style.capture {
                capture.reveal_on_frame(root, motion.content_out())?;
            } else {
                // Keep the backdrop composited while Windows leaves the full-screen game.
                smooth_compose::glass::fade(&root, Some(0.01), 1., motion.content_out(), Duration::from_millis(80))?;
            }
        }
        Ok(())
    }

    /// The picture of a carried window, if any of it is on this screen.
    fn card(&self, c: &Cargo) -> Option<Rect> {
        let (x, y) = self.point(c.at.0 - self.m.x, c.at.1 - self.m.y);
        let (w, h) = views::widgets::PREVIEW;
        let r = rect(x - c.grip.0, y - c.grip.1, w, h);
        (r.right() > 0.0 && r.x < self.ctx.w && r.bottom() > 0.0 && r.y < self.ctx.h).then_some(r)
    }
    pub fn concerns(&self, c: &Cargo) -> bool {
        c.to.is_some_and(|l| l.monitor == self.m.id) || self.card(c).is_some()
    }
    /// The pointer moves with a window, or without one again. Screens next to each other each show
    /// their part of the picture.
    pub fn haul(&mut self, st: &State, motion: Motion, cargo: Option<&Cargo>, dirty: u32) -> Result<()> {
        if cargo.is_none() && self.cargo.is_none() && self.target.is_none() {
            return Ok(());
        }
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        let size = (self.m.w as f32, self.m.h as f32);
        let card = cargo.and_then(|c| Some((What::Carried(c.win), self.card(c)?)));
        match (self.cargo.as_mut(), &card) {
            (Some(s), Some((what, r))) => s.update(&cx, what, *r, dirty, None)?,
            (None, Some((what, r))) => {
                // At once: it takes the place of what the pointer was on.
                let s = Surface::new(&cx, &self.style, size, what, *r, (0.0, 0.0))?;
                self.panels.Children()?.InsertAtTop(&s.glass.root)?;
                s.glass.show()?;
                self.cargo = Some(s);
            }
            (Some(_), None) => {
                let s = self.cargo.take().unwrap();
                s.glass.pop_out(motion.popover())?;
                self.leaving.push((s, None));
                self.thumbs.clear();
                self.thumbs_for.clear();
            }
            (None, None) => {}
        }
        if self.cargo.is_some() {
            self.thumbs_at = None;
            self.thumbs_for.clear();
            let list = self.wanted_pictures();
            self.thumbs.show(&list, 9.0 * self.scale);
        }

        let k = self.scale;
        let to = cargo.and_then(|c| c.to).filter(|l| l.monitor == self.m.id).map(|l| l.seen.offset(-self.m.x as f32, -self.m.y as f32).inset(3.0 * k, 3.0 * k));
        match (to, &self.target) {
            (Some(to), t) => {
                if t.is_none() {
                    let accent = st.pal.accent;
                    let f = [Frame::new(&self.gfx, size, (2.0 * k).round(), accent)?, Frame::new(&self.gfx, size, 0.0, accent.alpha(0.12))?];
                    for f in &f {
                        self.panels.Children()?.InsertAtBottom(&f.visual)?;
                    }
                    self.target = Some(f);
                }
                for f in self.target.iter().flatten() {
                    // It opens out of the picture.
                    if let (None, Some((_, r))) = (f.at(), &card) {
                        f.go(px(*r, k), 15.0 * k, None, motion.popover())?;
                    }
                    f.go(to, 11.0 * k, motion.follow(), motion.popover())?;
                }
            }
            (None, Some(t)) => {
                for f in t {
                    f.hide(motion.popover())?;
                }
            }
            (None, None) => {}
        }
        Ok(())
    }
    /// The open popover and what is between it and the edge, on the desktop.
    pub fn nest(&self, st: &State) -> Option<Rect> {
        let r = self.pop.as_ref()?.rect;
        let r = if st.cfg.bar.edge == Edge::Bottom { rect(r.x, r.y, r.w, self.ctx.h - r.y) } else { rect(r.x, 0.0, r.w, r.bottom()) };
        Some(px(r, self.scale).offset(self.m.x as f32, self.m.y as f32))
    }
    /// Drop the thumbnail composition device after a display or graphics reset and refresh any open preview.
    pub fn recover_thumbs(&mut self) {
        self.thumbs.recover();
        self.thumbs_for.clear();
        let list = self.wanted_pictures();
        if list.is_empty() {
            self.thumbs_at = None;
        } else {
            self.thumbs_for = list;
            self.thumbs_at = Some(Instant::now());
        }
    }
    /// Rebuild thumbnails only when their composition device has been lost.
    pub fn check_thumbs(&mut self) {
        if !self.thumbs.healthy() {
            self.recover_thumbs();
        }
    }
    /// Live pictures of windows belong to the compositor, not to our glass, so they are placed by hand. They
    /// cannot travel with it: they go when it sets out, and come when it is there.
    fn pictures(&mut self, motion: Motion) {
        let list = self.wanted_pictures();
        let now = Instant::now();
        let there = self.pop.as_ref().map_or(Duration::ZERO, |s| s.glass.left(now));
        let delay = if self.sheet.is_some() { motion.content_out() / 2 } else { motion.popover().max(there) };
        match plan_thumbs(&list, self.thumbs.shows(&list), self.thumbs_at, &self.thumbs_for, now, delay) {
            ThumbPlan::Clear => {
                self.thumbs.clear();
                self.thumbs_at = None;
                self.thumbs_for.clear();
            }
            ThumbPlan::Shown => {
                self.thumbs_at = None;
                self.thumbs_for.clear();
            }
            ThumbPlan::Keep => {}
            ThumbPlan::Wait(at) => {
                if !self.thumbs.any(&list) {
                    // The windows of another app, whose panel this was a moment ago.
                    self.thumbs.clear();
                }
                self.thumbs_for = list;
                self.thumbs_at = Some(at);
            }
        }
    }
    fn wanted_pictures(&self) -> Vec<(isize, Rect)> {
        let k = self.scale;
        [&self.sheet, &self.pop, &self.cargo].into_iter().flatten().flat_map(|s| s.page.out.thumbs.iter().map(move |(h, r)| (*h, px(r.offset(s.rect.x, s.rect.y), k)))).collect()
    }

    /// Take clicks exactly where there is glass.
    fn mask(&mut self, st: &State) {
        let k = self.scale;
        let mut v: Vec<_> = vec![];
        if self.side != Side::Here && !self.kept_off {
            // A thread at the edge brings the bar back.
            let strip = (2.0 * k).round().max(2.0) as i32;
            let y = if st.cfg.bar.edge == Edge::Bottom { self.m.h - strip } else { 0 };
            v.push((0, y, self.m.w, y + strip, 0));
        }
        let resting: Vec<Rect> = self.bar.iter().filter(|b| self.side.shows(b.0) && matches!(b.1.what, What::Island(_))).map(|b| self.to_the_edge(st, b.0, b.1.rect)).collect();
        for r in resting {
            let r = px(r, k);
            v.push((r.x as i32, r.y as i32, r.right() as i32, r.bottom() as i32, 0));
        }
        for s in self.bar.iter().filter(|b| self.side.shows(b.0)).map(|b| &b.1).chain([&self.pop, &self.sheet, &self.menu].into_iter().flatten()) {
            let r = px(s.rect, k);
            if s.what == What::Island(Island::Pill) && st.notch_closed(self.m.id) {
                // Approximate the flared shoulders with two short strips and a rounded base.
                let band = |inset: f32, top: f32, bottom: f32, radius: f32| {
                    let dx = (r.w * inset).round() as i32;
                    (r.x as i32 + dx, (r.h * top).round() as i32, r.right() as i32 - dx, (r.h * bottom).round() as i32, (r.h * radius).round() as i32)
                };
                v.push(band(0.17, 0., 0.25, 0.));
                v.push(band(0.23, 0., 0.55, 0.));
                v.push(band(0.25, 0., 1., 0.5));
            } else {
                v.push((r.x as i32, r.y as i32, r.right() as i32, r.bottom() as i32, (views::radius(&s.what, s.rect.h) * k) as i32));
            }
        }
        // The game must retain both focus and mouse clicks under the notice.
        if self.side == Side::Pill && st.game_monitor == Some(self.m.id) {
            v.clear();
        }
        if v != self.region {
            let bounds = smooth_core::layout::input_bounds(&v, self.m.w, self.m.h);
            if bounds != self.input_bounds {
                win::place(self.input, self.m.x + bounds.0, self.m.y + bounds.1, bounds.2, bounds.3);
                self.input_bounds = bounds;
            }
            win::region(self.input, (bounds.0, bounds.1), &v);
            self.region = v;
        }
    }

    /// The part between the middle of an island and the edge of the screen. It belongs to the island
    /// too: the edge is easy to hit, and the pointer is there when it has called the bar. The button for the
    /// desktop has all of its corner.
    fn to_the_edge(&self, st: &State, i: Island, r: Rect) -> Rect {
        let corner = i == Island::ShowDesktop && r.right() > self.ctx.w - layout::MARGIN - 1.0;
        let r = if corner { rect(r.x, r.y, self.ctx.w - r.x, r.h) } else { r };
        if i == Island::Pill && st.notch_closed(self.m.id) {
            rect(r.x, 0., r.w, (r.h * 0.1).max(1.))
        } else if self.at_bottom(st, i) {
            rect(r.x, r.cy(), r.w, self.ctx.h - r.cy())
        } else {
            rect(r.x, 0.0, r.w, r.cy().max(0.))
        }
    }

    /// The places whose list changed under its chrome since anyone asked.
    pub fn swapped(&mut self) -> Vec<Slot> {
        let mut out = vec![];
        for (i, s) in &mut self.bar {
            if std::mem::take(&mut s.swapped) {
                out.push(Slot::Bar(*i));
            }
        }
        for (slot, s) in [(Slot::Pop, &mut self.pop), (Slot::Settings, &mut self.settings), (Slot::Sheet, &mut self.sheet), (Slot::Menu, &mut self.menu)] {
            if let Some(s) = s {
                if std::mem::take(&mut s.swapped) {
                    out.push(slot);
                }
            }
        }
        for s in [&mut self.tip, &mut self.cargo].into_iter().flatten() {
            s.swapped = false;
        }
        out
    }
    pub fn surface(&self, s: Slot) -> Option<&Surface> {
        match s {
            Slot::Menu => self.menu.as_ref(),
            Slot::Sheet => self.sheet.as_ref(),
            Slot::Settings => self.settings.as_ref(),
            Slot::Pop => self.pop.as_ref(),
            Slot::Bar(i) => self.bar.iter().find(|b| b.0 == i).map(|b| &b.1),
        }
    }
    /// Do something to a surface that may paint.
    pub fn with<R>(&mut self, st: &State, motion: Motion, s: Slot, f: impl FnOnce(&Cx, &mut Surface) -> R) -> Option<R> {
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        let surface = match s {
            Slot::Menu => self.menu.as_mut(),
            Slot::Sheet => self.sheet.as_mut(),
            Slot::Settings => self.settings.as_mut(),
            Slot::Pop => self.pop.as_mut(),
            Slot::Bar(i) => self.bar.iter_mut().find(|b| b.0 == i).map(|b| &mut b.1),
        }?;
        Some(f(&cx, surface))
    }
    /// What is at a point, from the top layer down.
    pub fn hit(&self, st: &State, x: f32, y: f32) -> Option<(Slot, Option<Place>)> {
        let mut slots = vec![Slot::Menu, Slot::Sheet, Slot::Pop];
        // An open panel covers its neighbours.
        let (open, rest): (Vec<_>, Vec<_>) = self.bar.iter().filter(|b| self.side.shows(b.0)).partition(|b| !matches!(b.1.what, What::Island(_)));
        slots.extend(open.into_iter().chain(rest).map(|b| Slot::Bar(b.0)));
        slots.push(Slot::Settings);
        slots.into_iter().find_map(|s| {
            let f = self.surface(s)?;
            let below = || {
                let What::Island(i) = f.what else { return None };
                self.to_the_edge(st, i, f.rect).contains(x, y).then(|| ((x - f.rect.x).min(f.rect.w - 1.0), f.rect.h / 2.0))
            };
            let (lx, ly) = f.local(x, y).or_else(below)?;
            Some((s, f.page.hit(lx, ly)))
        })
    }
    pub fn spot(&self, s: Slot, p: Place) -> Option<(&Spot, Rect)> {
        let f = self.surface(s)?;
        Some((f.page.spot(p)?, f.page.place(p)?.offset(f.rect.x, f.rect.y)))
    }
    pub fn island(&self, i: Island) -> Option<Rect> {
        self.bar.iter().find(|b| b.0 == i).map(|b| b.1.rect)
    }

    /// The pointer is over the apps, at `x` in units of the interface, or no longer there.
    pub fn magnify(&self, x: Option<f32>, motion: Motion) {
        let _ = match x {
            Some(x) => {
                let left = self.island(Island::Apps).map_or(0.0, |r| r.x);
                self.lens.follow((x - left) * self.scale)
            }
            None => Ok(()),
        }
        .and_then(|_| self.lens.strength(x.is_some() as u8 as f32, motion.popover()));
    }
    pub fn lens_to(&self, x: f32) {
        let left = self.island(Island::Apps).map_or(0.0, |r| r.x);
        let _ = self.lens.follow((x - left) * self.scale);
    }

    pub fn levels(&self, v: &[f32; 5], time: Duration) {
        for (_, s) in &self.bar {
            s.page.levels(v, time);
        }
    }
    pub fn has_wave(&self) -> bool {
        self.bar.iter().any(|b| self.side.shows(b.0) && b.1.page.has_wave())
    }

    /// Send islands over the edge (`false`) or bring them back (`true`), in a wave that starts at
    /// `from`, a place along the bar, or ends there. Returns how long the last one is on its way.
    fn carry(&self, st: &State, motion: Motion, from: Option<f32>, which: impl Fn(Island) -> Option<bool>) -> Duration {
        let cx = Cx { gfx: &self.gfx, st, motion, ctx: self.ctx, scale: self.scale, lens: &self.lens };
        let x = from.unwrap_or(self.ctx.w / 2.0);
        // The pill alone comes out from below itself.
        let far = |r: Rect| if self.alone { 0.0 } else { (r.x - x).max(x - r.right()).max(0.0) };
        let list: Vec<_> = self.bar.iter().filter_map(|(i, s)| Some((*i, s, &self.carriers.iter().find(|c| c.0 == *i)?.1, which(*i)?))).collect();
        let (first, last) = list.iter().map(|l| far(l.1.rect)).fold((f32::MAX, 0.0f32), |a, f| (a.0.min(f), a.1.max(f)));
        let mut longest = Duration::ZERO;
        for (i, s, c, on) in list {
            let dy = if self.at_bottom(st, i) { 76.0 } else { -76.0 } * self.scale;
            let f = far(s.rect);
            // Gathered under the pointer, from where they spread out.
            let pull = if self.alone { 0.0 } else { ((x - s.rect.cx()) * 0.24).clamp(-150.0, 150.0) * self.scale };
            let _ = if on {
                let after = motion.wave(f - first);
                if i == Island::Apps {
                    let _ = s.page.emerge(&cx, x - s.rect.x, after);
                }
                // What grows from less swings further, so the place of the pointer stands out.
                let near = (1.0 - f / 600.0).max(0.0);
                c.enter(Away { x: pull, y: dy, scale: 0.66 - 0.36 * near }, motion.emerge(near), after, motion.content_out())
            } else {
                // The furthest go first, the last one is where the pointer was.
                let after = motion.wave((last - f) * 0.4);
                longest = longest.max(after);
                c.leave(Away { x: pull * 0.6, y: dy, scale: 0.72 }, motion.sink(), after, motion.popover())
            };
        }
        longest + motion.popover()
    }

    /// Step aside, or come back. `from`: where along the bar the pointer is, if it is on this screen.
    pub fn step_aside(&mut self, st: &State, motion: Motion, side: Side, from: Option<f32>) {
        let was = std::mem::replace(&mut self.side, side);
        if was == side {
            return;
        }
        if side.shows(Island::Pill) {
            let alone = side == Side::Pill;
            self.unseen |= !was.shows(Island::Pill) && self.alone != alone;
            self.alone = alone;
        }
        let time = self.carry(st, motion, from, |i| Some(side.shows(i)).filter(|on| *on != was.shows(i)));
        if side == Side::Gone {
            // Gone from the screen altogether, so the system can hand it to the video or the game.
            self.hide_at = Some(Instant::now() + time + Duration::from_millis(60));
            if !self.kept_off {
                win::raise(self.input);
            }
        } else if was == Side::Gone {
            self.wake();
        }
        self.mask(st);
    }
    fn wake(&mut self) {
        self.hide_at = None;
        win::visible(self.show, true);
        win::raise(self.show);
        win::raise(self.input);
    }
    /// Leave the edge to what is full screen: neither the pointer nor clicks end up with us there.
    pub fn keep_off(&mut self, st: &State, on: bool) {
        if std::mem::replace(&mut self.kept_off, on) != on {
            self.mask(st);
        }
    }
    /// The pointer touches the edge where the bar is hidden: answer at once.
    pub fn touched(&mut self, st: &State, motion: Motion, x: f32) {
        let time = motion.bloom();
        if time.is_zero() || self.side == Side::Here {
            return;
        }
        if self.side == Side::Gone {
            self.wake();
            self.hide_at = Some(Instant::now() + time);
        }
        let _ = self.touch.at(x * self.scale, if st.cfg.bar.edge == Edge::Bottom { self.m.h as f32 } else { 0.0 }, time);
    }
    /// An island rises to meet the pointer.
    pub fn lift(&self, st: &State, i: Island, up: bool, motion: Motion) {
        let Some(s) = self.surface(Slot::Bar(i)).filter(|s| i != Island::Apps && (!up || matches!(s.what, What::Island(_)))) else { return };
        let dy = if self.at_bottom(st, i) { -3.0 } else { 3.0 } * self.scale;
        let up = up && !(i == Island::Pill && st.notch_on(self.m.id));
        let _ = s.glass.lift(if up && !motion.reduced { dy.round() } else { 0.0 }, motion.follow());
    }
    /// Would something of this size show here, with the pointer there on the desktop?
    pub fn touches(&self, (w, h): (f32, f32), at: (i32, i32)) -> bool {
        // As it leans, it takes a little more.
        let (x, y, r) = (at.0 - self.m.x, at.1 - self.m.y, (w.max(h) * self.scale) as i32 + 40);
        x > -r && x < self.m.w + r && y > -r && y < self.m.h + r
    }
    /// Something of the stash hangs on the pointer. Screens next to each other show their part of it.
    pub fn hold(&mut self, motion: Motion, b: &Bitmap, size: (f32, f32), at: (i32, i32), lean: f32) -> Result<()> {
        let k = self.scale;
        if self.held.is_none() {
            if !self.touches(size, at) {
                return Ok(());
            }
            let (w, h) = ((size.0 * k).round(), (size.1 * k).round());
            // By its lower part, so that the place it goes to can be seen.
            let v = Held::new(&self.gfx, b, (w, h), (w / 2.0, h * 0.86), k, motion.follow())?;
            self.panels.Children()?.InsertAtTop(&v.root)?;
            self.held = Some(v);
            // Over windows that stay on top as well.
            self.raise();
        }
        let v = self.held.as_ref().unwrap();
        v.at((at.0 - self.m.x) as f32, (at.1 - self.m.y) as f32)?;
        v.lean(lean, motion.swing())
    }
    /// The button is up. What was held goes into the program below, or is gone at once.
    pub fn let_go(&mut self, motion: Motion, gently: bool) {
        let Some(v) = self.held.take() else { return };
        let time = if gently { motion.popover() } else { Duration::ZERO };
        if !time.is_zero() {
            let _ = v.leave(motion.retreat(), time);
        }
        self.fading_drags.push((v.root, Instant::now() + time));
    }
    pub fn end_flight(&mut self) -> bool {
        let Some(v) = self.shot_flight.take() else { return false };
        let _ = self.panels.Children().and_then(|c| c.Remove(&v));
        true
    }
    /// The picture of a screenshot flies from the pointer into the pill. Says when it is there; `None`
    /// if it cannot go.
    pub fn fly(&mut self, st: &State, motion: Motion, f: &Flight) -> Option<Duration> {
        if st.pill() != Pill::Shot {
            return None;
        }
        let (b, at) = (&f.picture, f.at);
        let time = motion.flight();
        let k = self.scale;
        let pill = self.surface(Slot::Bar(Island::Pill)).filter(|s| !time.is_zero() && self.side.shows(Island::Pill) && matches!(s.what, What::Island(_)))?.rect;
        let to = px(views::bar::shot_place(st)?.offset(pill.x, pill.y), k);
        // As large as the pointer can hold, and all of it on the screen.
        let w = (f.width * k).min(self.m.w as f32 / 3.0);
        let h = w * to.h / to.w;
        let on = |at: i32, size: f32, all: i32| (at as f32 - size / 2.0).clamp(12.0 * k, (all as f32 - size - 12.0 * k).max(12.0 * k));
        let from = rect(on(at.0 - self.m.x, w, self.m.w), on(at.1 - self.m.y, h, self.m.h), w, h);
        let v = smooth_compose::play::fly(&self.gfx, b, k, from, to, views::bar::SHOT_ROUND * k, f.fresh, time).ok()?;
        self.panels.Children().and_then(|c| c.InsertAtTop(&v)).ok()?;
        self.shot_flight = Some(v);
        Some(time)
    }
    /// Something has landed in an island: it gives way for a moment.
    pub fn land(&self, i: Island, motion: Motion) {
        if let Some(s) = self.surface(Slot::Bar(i)).filter(|_| !motion.reduced && self.side.shows(i)) {
            let _ = s.glass.press(true, None).and_then(|_| s.glass.press(false, motion.bounce()));
        }
    }
    /// For games: not even the thread at the edge stays.
    pub fn vanish(&self, gone: bool) {
        win::visible(self.input, !gone);
    }

    /// Finish what was scheduled. Returns when to look again.
    pub fn tick(&mut self, now: Instant) -> Option<Instant> {
        let mut next: Option<Instant> = None;
        let mut soon = |t: Option<Instant>| {
            if let Some(t) = t {
                next = Some(next.map_or(t, |n| n.min(t)));
            }
        };
        for s in self.bar.iter_mut().map(|b| &mut b.1).chain([&mut self.pop, &mut self.sheet, &mut self.settings, &mut self.menu, &mut self.tip, &mut self.cargo].into_iter().flatten()) {
            soon(s.tick(now));
        }
        self.leaving.retain_mut(|(s, c)| {
            let t = s.tick(now);
            soon(t);
            // A surface on its way out lives until its glass is hidden.
            let keep = s.glass.leaving();
            if !keep {
                let _ = match c {
                    Some(c) => self.bars.Children().and_then(|k| k.Remove(&c.visual)),
                    None => self.panels.Children().and_then(|k| k.Remove(&s.glass.root)),
                };
            }
            keep
        });
        if self.thumbs_at.is_some_and(|t| now >= t) {
            self.thumbs_at = None;
            self.thumbs_for.clear();
            let list = self.wanted_pictures();
            self.thumbs.show(&list, 9.0 * self.scale);
        }
        soon(self.thumbs_at);
        soon(self.capture_deadline());
        if let Some(cap) = &self.style.capture {
            soon(cap.expire_modules(now));
        }
        let panels = &self.panels;
        self.fading_drags.retain(|(v, t)| {
            if now >= *t {
                let _ = panels.Children().and_then(|c| c.Remove(v));
            }
            now < *t
        });
        soon(self.fading_drags.iter().map(|f| f.1).min());
        if self.hide_at.is_some_and(|t| now >= t) {
            self.hide_at = None;
            win::visible(self.show, false);
        }
        soon(self.hide_at);
        next
    }
    pub fn raise(&self) {
        if self.side != Side::Gone {
            win::raise(self.show);
            win::raise(self.input);
        } else if !self.kept_off {
            win::raise(self.input);
        }
    }
}

impl Drop for Overlay {
    fn drop(&mut self) {
        self.style.capture = None;
        self.thumbs.clear();
        self.strip = None;
        crate::uia::forget(self.input);
        crate::drop::refuse(self.input);
        win::destroy(self.input);
        win::destroy(self.show);
    }
}

#[derive(Debug, PartialEq)]
enum ThumbPlan {
    Clear,
    Shown,
    Keep,
    Wait(Instant),
}

/// Decide whether live window previews need a new reveal timer. Repeated refreshes while a popover
/// is still opening must keep the first deadline instead of pushing it forward indefinitely.
fn plan_thumbs(list: &[(isize, Rect)], shown: bool, pending_at: Option<Instant>, pending_for: &[(isize, Rect)], now: Instant, delay: Duration) -> ThumbPlan {
    if list.is_empty() {
        return ThumbPlan::Clear;
    }
    if shown {
        return ThumbPlan::Shown;
    }
    if pending_at.is_some() && pending_for == list {
        return ThumbPlan::Keep;
    }
    ThumbPlan::Wait(now + delay)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn refreshes_do_not_starve_pending_window_previews() {
        let t0 = Instant::now();
        let delay = Duration::from_millis(180);
        let a = [(1, rect(10.0, 20.0, 160.0, 90.0))];
        let b = [(2, rect(10.0, 20.0, 160.0, 90.0))];

        assert_eq!(plan_thumbs(&a, false, None, &[], t0, delay), ThumbPlan::Wait(t0 + delay));
        // Another refresh arrives before the reveal deadline: keep the original deadline.
        assert_eq!(plan_thumbs(&a, false, Some(t0 + delay), &a, t0 + Duration::from_millis(80), delay), ThumbPlan::Keep);
        // Once shown on a healthy device, no extra timer is armed.
        assert_eq!(plan_thumbs(&a, true, None, &[], t0 + delay, delay), ThumbPlan::Shown);
        // Switching to another app reschedules for the new target.
        assert_eq!(plan_thumbs(&b, false, Some(t0 + delay), &a, t0 + Duration::from_millis(100), delay), ThumbPlan::Wait(t0 + Duration::from_millis(100) + delay));
        // If the preview device is lost (`shown == false`), a refresh schedules recovery immediately.
        assert_eq!(plan_thumbs(&a, false, None, &[], t0 + Duration::from_secs(5), delay), ThumbPlan::Wait(t0 + Duration::from_secs(5) + delay));
        assert_eq!(plan_thumbs(&[], false, Some(t0 + delay), &a, t0, delay), ThumbPlan::Clear);
    }
    #[test]
    fn floating_panels_leave_their_islands_in_place() {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        let mut st = State::new(Default::default(), look);
        for floating in [false, true, false] {
            st.cfg.bar.floating_panels = floating;
            assert_eq!(grows_from(&st, &What::Start), (!floating).then_some(Island::Apps));
            for what in [What::Home, What::Clips, What::Code, What::Shot] {
                assert_eq!(grows_from(&st, &what), (!floating).then_some(Island::Pill));
            }
            for what in [What::Quick(Quick::Main), What::Weather, What::Calendar] {
                assert_eq!(grows_from(&st, &what), (!floating).then_some(Island::Status));
            }
            for i in [Island::Cpu, Island::Memory, Island::Disk, Island::Network, Island::Printers, Island::Ai, Island::Github, Island::ScreenTime, Island::Wallpaper] {
                assert_eq!(grows_from(&st, &What::Widget(i)), (!floating).then_some(i));
            }
            assert_eq!(grows_from(&st, &What::Widget(Island::Apps)), None);
            assert_eq!(grows_from(&st, &What::Windows(String::new())), None);
        }
    }
    #[test]
    fn events_stay_on_the_island_that_opened_the_calendar() {
        for (view, root, owner) in [(DayView::Home, What::Home, Island::Pill), (DayView::Calendar, What::Calendar, Island::Status)] {
            let list = What::Events(view);
            let detail = What::Event(Default::default(), view, false);
            let from_list = What::Event(Default::default(), view, true);
            for w in [&root, &list, &detail, &from_list] {
                assert_eq!(panel_owner(w), Some(owner));
            }
            assert_eq!(from_list.agenda_back(), Some(list.clone()));
            assert_eq!(list.agenda_back(), Some(root.clone()));
            assert_eq!(detail.agenda_back(), Some(root));
        }
    }
    #[test]
    fn only_a_visible_notice_needs_capture_during_a_game() {
        for settings in [false, true] {
            assert!(Side::Pill.needs_capture(true, settings));
            for side in [Side::Gone, Side::Here, Side::Panel] {
                assert!(!side.needs_capture(true, settings));
            }
            assert_eq!(Side::Gone.needs_capture(false, settings), settings);
            assert!(Side::Here.needs_capture(false, settings));
        }
    }

    fn register_once() {
        static CLASSES: std::sync::Once = std::sync::Once::new();
        CLASSES.call_once(|| win::register().unwrap());
    }

    #[test]
    #[ignore = "manual integration with visible WPF modules in an isolated Smooth profile"]
    fn shared_module_glass() {
        use windows::Win32::UI::WindowsAndMessaging::*;
        let home = std::path::PathBuf::from(std::env::var_os("SMOOTH_HOME").unwrap());
        assert!(home.join("test-profile").is_file());
        let e = crate::ui::tests::Easel::new();
        register_once();
        let host = win::host().unwrap();
        let m = smooth_platform::util::monitors().into_iter().find(|m| m.primary).unwrap();
        let mut st = crate::ui::tests::state();
        st.cfg.look.glass_theme = true;
        st.cfg.look.live_refraction = true;
        st.cfg.look.glass = smooth_core::config::Glass::Live;
        let mut o = Overlay::new(&e.gfx, &st, &m).unwrap();
        o.side = Side::Here;
        o.style.blur = 1.1;
        let since = Instant::now();
        let mut last = since;
        let mut hits = 0;
        let mut painted = false;
        while since.elapsed().as_secs() < 90 && !home.join("stop").exists() {
            let recording = !home.join("gpu").exists();
            if o.style.capture.is_none() || st.cfg.look.recording_glass != recording {
                st.cfg.look.recording_glass = recording;
                o.sync_capture(&st, Motion::default(), true, false).unwrap();
                win::glass_mode(host, o.glass_mode().unwrap_or(0));
            }
            unsafe {
                let mut msg = MSG::default();
                while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            while let Some(ev) = win::next() {
                if let win::Ev::ModuleGlass(h) = ev {
                    o.module_glass(h);
                    hits += 1;
                }
            }
            if let Some(cap) = &o.style.capture {
                cap.expire_modules(Instant::now());
                if last.elapsed().as_millis() > 500 {
                    let count = cap.module_count();
                    painted |= count > 0 && cap.frames.get() > 0;
                    eprintln!("mode={} requests={hits} panes={count} frames={} failed={}", if recording { "recording" } else { "gpu" }, cap.frames.get(), cap.failed.get());
                    last = Instant::now();
                }
            }
            std::thread::sleep(Duration::from_millis(3));
        }
        win::destroy(host);
        assert!(painted);
    }

    #[test]
    #[ignore = "uses the primary monitor and Windows capture permissions"]
    fn failed_gpu_session_restarts_and_can_switch_source() {
        let e = crate::ui::tests::Easel::new();
        register_once();
        let m = smooth_platform::util::monitors().into_iter().find(|m| m.primary).unwrap();
        let mut st = crate::ui::tests::state();
        st.cfg.look.glass_theme = true;
        st.cfg.look.live_refraction = true;
        st.cfg.look.glass = smooth_core::config::Glass::Live;
        let mut o = Overlay::new(&e.gfx, &st, &m).unwrap();
        o.side = Side::Here;
        let sync = |o: &mut Overlay, st: &State| o.sync_capture(st, Motion::default(), true, false).unwrap();
        sync(&mut o, &st);
        o.refresh(&st, Motion::default(), &Shown::default(), views::topic::ALL).unwrap();
        let wait_for_bar = |o: &Overlay| {
            use windows::Win32::UI::WindowsAndMessaging::*;
            let cap = o.style.capture.as_ref().unwrap();
            let start = Instant::now();
            while o.glass_islands() < o.bar.len() && !cap.failed.get() && start.elapsed() < Duration::from_secs(3) {
                unsafe {
                    let mut msg = MSG::default();
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
                std::thread::sleep(Duration::from_millis(3));
            }
            assert!(!cap.recording() && cap.frames.get() > 0 && !cap.failed.get());
            assert!(!o.bar.is_empty());
            assert_eq!(o.glass_islands(), o.bar.len());
        };
        wait_for_bar(&o);
        for _ in 0..2 {
            st.game_monitor = Some(m.id);
            sync(&mut o, &st);
            assert!(o.style.capture.is_none());
            st.game_monitor = None;
            sync(&mut o, &st);
            wait_for_bar(&o);
            eprintln!("Resumed Glass border required: {:?}", o.glass_border_required());
        }
        st.cfg.look.blur = 80;
        o.restyle(&st, Motion::default(), false, None).unwrap();
        wait_for_bar(&o);
        o.style.capture.as_ref().unwrap().failed.set(true);
        sync(&mut o, &st);
        assert!(o.style.capture.is_none());
        let retry = o.capture_deadline().unwrap();
        assert!(retry > Instant::now());
        sync(&mut o, &st);
        assert_eq!(o.capture_deadline(), Some(retry));
        o.capture_retry.as_mut().unwrap().1 = Instant::now();
        sync(&mut o, &st);
        assert!(!o.style.capture.as_ref().unwrap().failed.get());
        st.cfg.look.recording_glass = true;
        sync(&mut o, &st);
        assert!(o.style.capture.as_ref().unwrap().recording());
        st.cfg.look.recording_glass = false;
        sync(&mut o, &st);
        if o.style.capture.is_none() {
            assert!(o.capture_deadline().is_some());
        }
        st.cfg.look.live_refraction = false;
        sync(&mut o, &st);
        assert!(o.capture_deadline().is_none());
    }

    #[test]
    fn notch_input_is_confined_to_the_top_and_media_controls_replace_the_wave() {
        let e = crate::ui::tests::Easel::new();
        register_once();
        let m = Monitor { id: 1, name: "test".into(), x: -30000, y: -30000, w: 1920, h: 1080, scale: 1.5, primary: true };
        let mut st = crate::ui::tests::state();
        st.cfg.bar.notch = true;
        st.cfg.bar.drop_dot = false;
        st.cfg.bar.drop_shadow = false;
        st.cfg.bar.edge = Edge::Bottom;
        st.cfg.bar.keys = true;
        st.track = Some(crate::state::tests::track("music", true));
        let mut o = Overlay::new(&e.gfx, &st, &m).unwrap();
        let motion = Motion::default();
        o.restyle(&st, motion, false, None).unwrap();
        let refresh = |o: &mut Overlay, s: &State| o.refresh(s, motion, &Shown::default(), views::topic::ALL).unwrap();
        refresh(&mut o, &st);
        let shadow = |o: &Overlay| o.surface(Slot::Bar(Island::Pill)).unwrap().glass.shadow_visible().unwrap();
        assert!(!shadow(&o));
        let x = o.ctx.w / 2.;
        assert!(matches!(o.hit(&st, x, 1.), Some((Slot::Bar(Island::Pill), Some(_)))));
        assert!(o.hit(&st, x, 70.).is_none());
        let drop = px(o.island(Island::Pill).unwrap(), o.scale);
        let width_at = |y| o.region.iter().filter(|r| r.1 <= y && r.3 > y && r.0 < drop.cx() as i32 && r.2 > drop.cx() as i32).map(|r| r.2 - r.0).max().unwrap();
        assert_eq!(width_at(0), drop.w as i32);
        assert!(width_at(drop.h as i32 - 1) < width_at(0));
        assert!(!o.has_wave());
        o.lift(&st, Island::Pill, true, motion);
        st.notch_song = true;
        refresh(&mut o, &st);
        let glass = &o.surface(Slot::Bar(Island::Pill)).unwrap().glass;
        assert!(!glass.is_drop());
        assert_eq!(glass.root.Offset().unwrap().Y, 0.);
        for ms in [0, 40, 100, 250, 500] {
            assert_eq!(glass.shape(Instant::now() + Duration::from_millis(ms)).rect.y, 0.);
        }
        glass.press(true, motion.feedback()).unwrap();
        assert_eq!(glass.root.CenterPoint().unwrap().Y, 0.);
        glass.press(false, motion.feedback()).unwrap();
        let r = o.island(Island::Pill).unwrap();
        assert!(o.has_wave());
        assert!(shadow(&o));
        assert!(r.y == 0. && r.w > 200.);
        st.keys = Some(Keys { monitor: m.id, width: r.w, hold: false });
        refresh(&mut o, &st);
        assert!(!o.has_wave());
        assert_eq!(o.island(Island::Pill).unwrap(), r);
        assert!(o.hit(&st, x, 100.).is_none());
        st.keys = None;
        st.notch_song = false;
        st.cfg.bar.notch_motion = false;
        refresh(&mut o, &st);
        assert_eq!(o.island(Island::Pill).unwrap().bottom(), 15.);
        assert!(!shadow(&o));
        st.cfg.bar.drop_shadow = true;
        st.cfg.bar.pill_shadow = false;
        refresh(&mut o, &st);
        assert!(shadow(&o));
        st.notch_open = Some(m.id);
        refresh(&mut o, &st);
        assert!(!shadow(&o));
        st.cfg.bar.notch = false;
        refresh(&mut o, &st);
        assert!(!shadow(&o));
        st.cfg.bar.pill_shadow = true;
        refresh(&mut o, &st);
        assert!(shadow(&o));
    }
    #[test]
    fn hdr_game_notice_uses_the_bottom_even_with_a_top_bar() {
        let e = crate::ui::tests::Easel::new();
        register_once();
        let m = Monitor { id: 1, name: "test".into(), x: -30000, y: -30000, w: 2560, h: 1440, scale: 1.5, primary: true };
        let mut st = crate::ui::tests::state();
        st.cfg.bar.edge = Edge::Top;
        st.cfg.look.glass_theme = true;
        st.cfg.look.live_refraction = false;
        st.cfg.look.tint = 0.3;
        st.pal = st.cfg.look.palette(true, st.accent);
        st.cfg.alerts.in_pill = true;
        let note = smooth_platform::notify::Note { id: 0, app: "Smooth".into(), aumid: String::new(), title: "CS2".into(), body: "Next round".into(), at: 0, face: None, click: None };
        st.toast = Some(Toast { note, until: Instant::now() + Duration::from_secs(5), to: To::Window(0, 0) });
        st.main = m.id;
        st.bars = vec![m.id];
        st.cfg.bar.notch = true;
        st.game_monitor = Some(m.id);
        let mut o = Overlay::new(&e.gfx, &st, &m).unwrap();
        o.hdr = true;
        let motion = Motion::default();
        o.restyle(&st, motion, false, None).unwrap();
        o.step_aside(&st, motion, Side::Pill, None);
        o.sync_capture(&st, motion, true, true).unwrap();
        o.refresh(&st, motion, &Shown::default(), views::topic::ALL).unwrap();
        let r = o.island(Island::Pill).unwrap();
        assert!(o.style.hdr_game && o.style.capture.is_none() && o.region.is_empty());
        let glass = &o.surface(Slot::Bar(Island::Pill)).unwrap().glass;
        let brushes: Vec<_> = glass.content.Parent().unwrap().Children().unwrap().into_iter().filter_map(|v| v.cast::<SpriteVisual>().ok()?.Brush().ok()).collect();
        assert!(brushes.iter().any(|b| b.cast::<CompositionEffectBrush>().is_ok()), "live blur must remain on the HDR notice");
        let tint = brushes.iter().find_map(|b| b.cast::<CompositionLinearGradientBrush>().ok()).unwrap();
        let alpha = tint.ColorStops().unwrap().GetAt(0).unwrap().Color().unwrap().A;
        assert!(alpha > (st.pal.tint.0.a * 255.) as u8 && alpha < 255);
        assert!((r.cx() - o.ctx.w / 2.).abs() <= 0.5 && (o.ctx.h - r.bottom() - layout::MARGIN).abs() < 0.01);
        st.game_monitor = None;
        o.start_from_game = true;
        o.step_aside(&st, motion, Side::Here, None);
        o.sync_capture(&st, motion, true, false).unwrap();
        let start = Panel { what: What::Start, monitor: m.id, from: r };
        o.refresh(&st, motion, &Shown { panel: Some(start), ..Default::default() }, views::topic::ALL).unwrap();
        assert!(!o.start_from_game && !o.style.hdr_game && !o.region.is_empty());
        assert_eq!(o.island(Island::Pill).unwrap().y, 0.);
    }

    #[test]
    fn the_bar_leaves_only_when_nobody_needs_it() {
        let away = Scene { away: true, ..Default::default() };
        assert_eq!(Side::of(Scene { news: true, middle: true, ..Default::default() }), Side::Here);
        assert_eq!(Side::of(away), Side::Gone);
        assert_eq!(Side::of(Scene { revealed: true, ..away }), Side::Here);
        assert_eq!(Side::of(Scene { used: true, news: true, ..away }), Side::Here);
        assert_eq!(Side::of(Scene { news: true, middle: true, ..away }), Side::Pill);
        assert_eq!(Side::of(Scene { middle: true, ..away }), Side::Panel);
        assert!(Side::Pill.shows(Island::Pill) && !Side::Pill.shows(Island::Apps));
    }
}
