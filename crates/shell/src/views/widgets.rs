//! The panels that open above the smaller islands.
use super::bar::*;
use crate::state::*;
use crate::ui::*;
use smooth_core::config::{Count, Island, Seat, Units};
use smooth_core::date::{Date, DAY};
use smooth_core::feeds::air_level;
use smooth_core::i18n::{capital, plural, span, tr, weekday, weekday_short};
use smooth_core::usage::{seats, Plan, Window};
use smooth_core::{rect, Rect};
use smooth_platform::media::{Button, Cmd, Player};
use smooth_platform::wins::Win;

const PAD: f32 = 18.0;
const TOP: usize = 6;
const TRANSPORT: f32 = 44.0;
/// One window among those of an app.
pub const PREVIEW: (f32, f32) = (230.0, 170.0);

pub fn size(st: &State, ctx: Ctx, w: &What) -> (f32, f32) {
    let max = ctx.h - 90.0;
    match w {
        What::Weather => (400.0, WEATHER + forecast(st, max) as f32 * FORECAST),
        What::Windows(id) => {
            let n = st.windows_on(id, ctx.monitor).len().max(1);
            let cols = n.min(4) as f32;
            let keys = if preview_player(st, id).is_some() { TRANSPORT } else { 0.0 };
            (cols * 236.0 + 20.0, (n.div_ceil(4) as f32 * 176.0 + 20.0 + keys).min(max))
        }
        What::Widget(i) => match i {
            Island::Cpu => (380.0, (PAD * 2.0 + 30.0 + 160.0 + 34.0 + TOP as f32 * 38.0).min(max)),
            Island::Memory => (340.0, PAD * 2.0 + 30.0 + 92.0 + 34.0 + TOP as f32 * 38.0),
            Island::Batteries => (356., (PAD * 2. + 30. + (st.net.batteries.len().clamp(2, 7) as f32) * 62.).min(max)),
            Island::Network => (400.0, (PAD * 2.0 + 30.0 + 150.0 + 66.0 + 60.0 + 5.0 * 32.0).min(max)),
            Island::Disk => (330.0, PAD * 2.0 + 34.0 + st.stats.disks.len().max(1) as f32 * 72.0 + 40.0),
            Island::Ai => (404.0, (PAD * 2.0 + 34.0 + if plans(st).next().is_none() { 210.0 } else { plans_height(st) - 10.0 }).min(max).min(620.0)),
            Island::Assistant => {
                let (cols, rows) = ha_grid(st);
                let pitch = if cols == 1 { 196. } else { 160. };
                (PAD * 2. + cols as f32 * pitch - 10., (114. + rows as f32 * pitch).min(max))
            }
            Island::Github => (400.0, 260.0),
            Island::Printers => (
                400.0,
                match st.cfg.bar.printers.len() {
                    0 => 164.,
                    1 => 506.0_f32.min(max),
                    _ => 568.0_f32.min(max),
                },
            ),
            Island::ScreenTime => (350.0, PAD * 2.0 + 40.0 + 60.0 + 118.0 + 8.0 + 6.0 * 38.0),
            Island::Wallpaper => (440.0, 460.0f32.min(max)),
            Island::Apps => {
                let n = st.tasks_on(ctx.monitor).len().saturating_sub(ctx.apps).max(1);
                (n.min(5) as f32 * 84.0 + 24.0, (n.div_ceil(5) as f32 * 86.0 + 24.0).min(max))
            }
            _ => (300.0, 200.0),
        },
        _ => (300.0, 200.0),
    }
}

fn ha_grid(st: &State) -> (usize, usize) {
    let count = st.assistant.as_ref().map_or_else(|| st.cfg.feeds.assistant.as_ref().map_or(1, |a| a.entities.len()), Vec::len).clamp(1, 6);
    let columns = match count {
        1 => 1,
        2 | 4 => 2,
        _ => 3,
    };
    (columns, count.div_ceil(columns))
}

fn assistant(ui: &mut Ui, mut a: Rect) {
    use crate::ha::Action;
    use smooth_core::color::rgb;
    let (st, c) = (ui.st, ui.c);
    let mut head = a.cut_top(30.);
    ui.icon_button(head.cut_right(30.), g::SETTINGS, tr("Open settings"), Act::Open(What::Settings(Page::Assistant))).tip = Some(tr("Open settings").into());
    ui.text("Home Assistant", head, 15., 600, c.text);
    a.cut_top(10.);
    ui.button(a.cut_bottom(36.), Some(g::EDIT), tr("Edit entities"), Kind::Normal, Act::Ha(Action::Edit));
    a.cut_bottom(12.);
    let Some(rows) = &st.assistant else {
        let status = if st.ha_session.as_ref().is_some_and(|s| s.denied()) {
            tr("Access denied")
        } else if st.ha_query.is_some() {
            tr("Connecting…")
        } else if st.cfg.feeds.assistant.is_some() {
            tr("Connection failed")
        } else {
            tr("Open settings")
        };
        ui.center(status, a, 13., 400, c.dim);
        return;
    };
    let (cols, lines) = ha_grid(st);
    let side = ((a.w + 10.) / cols as f32).min((a.h + 10.) / lines as f32) - 10.;
    let start = a.cx() - (cols as f32 * (side + 10.) - 10.) / 2.;
    for (i, e) in rows.iter().enumerate() {
        let tile = rect(start + (i % cols) as f32 * (side + 10.), a.y + (i / cols) as f32 * (side + 10.), side, side);
        let light = st.lights.preview(e);
        let on = light.is_some_and(|l| l.on);
        let bulb = e.id.starts_with("light.");
        let warm = if c.dark { rgb(0xffcf70) } else { rgb(0x965300) };
        let tint = if on {
            warm
        } else if bulb {
            c.dim
        } else {
            c.accent
        };
        let glyph = if bulb {
            g::BULB
        } else if e.value.ends_with("°C") || e.value.ends_with("°F") {
            g::SUN
        } else if e.value.ends_with(" W") || e.value.ends_with(" kWh") {
            g::BOLT
        } else if e.id.starts_with("switch.") {
            g::POWER
        } else if e.id.starts_with("camera.") {
            g::CAMERA
        } else if e.id.starts_with("lock.") {
            g::LOCK
        } else {
            g::SPEED
        };
        ui.p.fill(tile, 18., c.card);
        if on {
            ui.p.fill_gradient(tile, 18., &[(0., warm.alpha(0.18)), (1., warm.alpha(0.04))], false);
            ui.p.stroke(tile, 18., 1., warm.alpha(0.35));
        }
        let icon = rect(tile.x + 13., tile.y + 12., 38., 38.);
        ui.p.circle(icon.cx(), icon.cy(), 19., tint.alpha(0.13));
        ui.p.icon(glyph, icon, 21., tint);
        if let Some(l) = light {
            let switch = rect(tile.right() - 45., tile.y + 22., 32., 18.);
            ui.p.fill(switch, 9., if on { warm } else { c.track });
            ui.p.circle(
                if on { switch.right() - 9. } else { switch.x + 9. },
                switch.cy(),
                6.,
                if on && c.dark {
                    rgb(0x422a12)
                } else if on {
                    rgb(0xffffff)
                } else {
                    c.dim
                },
            );
            let spot = ui.spot(tile, &e.name, 18., Act::Ha(Action::Light(e.id.clone())));
            spot.role = Role::Toggle(l.on);
            spot.detail = crate::ha::label(e, light);
            spot.tip = Some(if l.dimmable { format!("{} · {}", e.name, tr("Scroll to adjust brightness")) } else { e.name.clone() });
            if l.dimmable {
                let track = rect(tile.x + 14., tile.bottom() - 14., side - 28., 4.);
                ui.p.fill(track, 2., c.track);
                if let Some(p) = l.percent {
                    ui.p.fill(rect(track.x, track.y, (track.w * p as f32 / 100.).max(4.), track.h), 2., warm);
                }
            }
        }
        ui.para(&e.name, rect(tile.x + 14., tile.y + 55., side - 28., (side - 104.).max(16.)), 13., c.text);
        ui.text(&crate::ha::label(e, light), rect(tile.x + 14., tile.bottom() - 44., side - 28., 22.), 14., 600, tint);
    }
}

fn title(ui: &mut Ui, a: &mut Rect, s: &str, right: &str) {
    let mut h = a.cut_top(24.0);
    a.cut_top(6.0);
    let w = ui.p.measure(right, 12.5, 400) + 4.0;
    ui.right(right, h.cut_right(w), 12.5, 400, ui.c.dim);
    ui.text(s, h, 15.0, 600, ui.c.text);
}

pub fn draw(ui: &mut Ui, w: &What) {
    let (st, c) = (ui.st, ui.c);
    let mut a = super::panel_area(ui, w).inset(PAD, PAD);
    let i = match w {
        What::Weather => return weather(ui, a),
        What::Windows(id) => return app_windows(ui, id),
        What::Carried(h) => {
            if let Some(w) = st.wins.iter().find(|w| w.hwnd == *h) {
                preview(ui, w, ui.p.area(), false, None);
            }
            return;
        }
        What::Widget(i) => *i,
        _ => return,
    };
    match i {
        Island::Memory => {
            let s = &st.stats;
            let v = if s.mem_total > 0 { s.mem_used as f32 / s.mem_total as f32 } else { 0.0 };
            title(ui, &mut a, tr("Memory"), &format!("{} / {}", bytes(s.mem_used), bytes(s.mem_total)));
            big(ui, &mut a, v, tr("in use"));
            top(ui, a, true);
        }
        Island::Cpu => {
            let (s, time) = history_value(st);
            title(ui, &mut a, tr("Processor"), &time);
            let card = a.cut_top(148.0);
            a.cut_top(12.0);
            ui.card(card);
            let mut plot = card.inset(14.0, 14.0);
            let line = plot.cut_top(28.0);
            let gpu = st.cfg.bar.gpu;
            let gpu_heat = if c.dark { smooth_core::color::rgb(0xff97cf) } else { smooth_core::color::rgb(0xa32573) };
            for ((label, col, temp, heat), mut slot) in
                [(format!("CPU {}", percent(s.cpu)), c.accent, s.temperature, c.warn), (format!("GPU {}", gpu_load(s.gpu)), c.good, s.gpu_temperature, gpu_heat)]
                    .into_iter()
                    .zip(line.columns(if gpu { 2 } else { 1 }, 12.0))
            {
                ui.p.circle(slot.x + 3.0, slot.cy(), 3.5, col);
                slot.cut_left(12.0);
                let width = ui.p.measure(&label, 13.5, 600).ceil();
                ui.text(&label, slot.cut_left(width), 13.5, 600, c.text);
                slot.cut_left(8.0);
                ui.p.circle(slot.x + 3.0, slot.cy(), 3.5, heat);
                slot.cut_left(12.0);
                ui.text(&temperature(temp), slot, 13.5, 600, c.text);
            }
            if s.cpu_watts.is_some() || gpu && s.gpu_watts.is_some() {
                for (value, col) in [s.cpu_watts, s.gpu_watts].into_iter().zip(plot.cut_top(20.).columns(if gpu { 2 } else { 1 }, 12.)) {
                    if let Some(w) = value {
                        ui.text(&format!("{w:.1} W"), col, 13., 500, c.dim);
                    }
                }
            } else {
                plot.cut_top(12.);
            }
            history_plot(ui, plot);
            series(ui, plot, c.accent, true, |s| Some(s.cpu));
            series(ui, plot, c.warn, false, |s| s.temperature.map(|v| v / 120.0));
            if gpu {
                series(ui, plot, c.good, false, |s| s.gpu);
                series(ui, plot, gpu_heat, false, |s| s.gpu_temperature.map(|v| v / 120.0));
            }
            top(ui, a, false);
        }
        Island::Batteries => {
            title(ui, &mut a, tr("Batteries"), "");
            if st.net.batteries.is_empty() {
                ui.empty(a, g::BATTERY[0], tr("No numbers yet"), "Bluetooth · USB · XInput");
            } else {
                ui.out.body = Some((a, st.net.batteries.len() as f32 * 62.));
            }
        }
        Island::Network => {
            let (s, time) = history_value(st);
            title(
                ui,
                &mut a,
                tr("Network"),
                if !time.is_empty() {
                    &time
                } else if st.net.name.is_empty() {
                    tr("Not connected")
                } else {
                    &st.net.name
                },
            );
            let r = a.cut_top(138.0);
            a.cut_top(12.0);
            ui.card(r);
            let peak = st.history.iter().flat_map(|t| [t.down, t.up]).fold(64.0 * 1024.0, f64::max);
            let plot = r.inset(12.0, 16.0);
            history_plot(ui, plot);
            series(ui, plot, c.accent, true, |s| Some((s.down / peak) as f32));
            series(ui, plot, c.good, false, |s| Some((s.up / peak) as f32));
            ui.right(&speed(peak), rect(r.x, r.y + 5.0, r.w - 10.0, 14.0), 10.5, 400, c.faint);
            for (r, (l, v, col)) in a.cut_top(66.0).columns(2, 10.0).into_iter().zip([(tr("Download"), s.down, c.accent), (tr("Upload"), s.up, c.good)]) {
                ui.card(r);
                ui.p.circle(r.x + 17.0, r.y + 21.0, 4.0, col);
                ui.text(l, rect(r.x + 28.0, r.y + 11.0, r.w - 34.0, 18.0), 12.0, 400, c.dim);
                ui.text(&speed(v), rect(r.x + 14.0, r.y + 31.0, r.w - 20.0, 22.0), 15.0, 600, c.text);
            }
            a.cut_top(14.0);
            ui.segments(
                a.cut_top(36.),
                &[(format!("{} · 1 {}", tr("Downloaded"), tr("min")), !st.rate_mode, Act::NetworkRates(false)), (tr("Live app speeds").into(), st.rate_mode, Act::NetworkRates(true))],
            );
            a.cut_top(10.);
            if st.rate_mode && st.rate_busy {
                ui.center(tr("Connecting…"), a, 13., 400, c.dim);
                return;
            }
            if st.rate_mode && (!st.cfg.bar.network_reader || st.rates.is_none()) {
                let mut box_area = a.center(a.w, 94.);
                ui.para(tr("Task Scheduler requires one-time administrator approval"), box_area.cut_top(50.), 13., c.dim);
                ui.button(box_area.center(148., 36.), None, tr("Set up"), Kind::Normal, Act::NetworkReader(true));
                return;
            }
            let rows = if st.rate_mode { st.rates.as_ref().map(Vec::len) } else { st.network_apps.as_ref().map(Vec::len) };
            match rows {
                None => ui.text(tr("Not available"), a, 12.5, 400, c.dim),
                Some(0) => ui.text(tr("No numbers yet"), a, 12.5, 400, c.dim),
                Some(n) => {
                    for i in 0..n {
                        if a.h < 31.0 {
                            break;
                        }
                        let mut row = a.cut_top(32.0);
                        ui.text(&(i + 1).to_string(), row.cut_left(24.0), 12.5, 600, c.dim);
                        let name = if st.rate_mode {
                            let app = &st.rates.as_ref().unwrap()[i];
                            for (arrow, n, col) in [("↑", app.up, c.good), ("↓", app.down, c.accent)] {
                                let label = if n < 1024 { format!("{n} B{}", tr("/s")) } else { speed(n as f64) };
                                ui.right(&format!("{arrow} {label}"), row.cut_right(102.), 12.5, 600, col);
                            }
                            &app.name
                        } else {
                            let (name, total) = &st.network_apps.as_ref().unwrap()[i];
                            let amount = if *total < 1024 { format!("{total} B") } else { bytes(*total) };
                            ui.right(&amount, row.cut_right(92.0), 13.0, 600, c.text);
                            name
                        };
                        ui.text(name, row, 13.0, 400, c.text);
                    }
                }
            }
        }
        Island::Disk => {
            title(ui, &mut a, tr("Disks"), "");
            a.cut_top(4.0);
            for d in &st.stats.disks {
                let r = a.cut_top(72.0).inset(0.0, 4.0);
                ui.card(r);
                let mut q = r.inset(14.0, 11.0);
                let name = if d.label.is_empty() { format!("{} {}:", tr("Disk"), d.letter) } else { format!("{} ({}:)", d.label, d.letter) };
                let mut t = q.cut_top(20.0);
                ui.right(&format!("{} · {}", tr("{} active").replace("{}", &percent(d.busy)), tr("{} free").replace("{}", &bytes(d.free))), t.cut_right(180.0), 12.0, 400, c.dim);
                ui.text(&name, t, 13.0, 600, c.text);
                let b = rect(q.x, q.bottom() - 10.0, q.w, 7.0);
                let v = 1.0 - d.free as f32 / d.total.max(1) as f32;
                ui.p.fill(b, 3.5, c.track);
                ui.p.fill(rect(b.x, b.y, (b.w * v).max(7.0), b.h), 3.5, load_color(&c, v));
                ui.spot(r, &name, 16.0, Act::Url(format!("{}:\\", d.letter)));
            }
            a.cut_top(6.0);
            ui.button(a.cut_top(34.0), None, tr("Free up space"), Kind::Normal, Act::Url("ms-settings:storagesense".into()));
        }
        Island::Ai => limits(ui, a),
        Island::Assistant => assistant(ui, a),
        Island::Github => github(ui, a),
        Island::Printers => printers(ui, a),
        Island::ScreenTime => screen(ui, a),
        Island::Wallpaper => {
            title(ui, &mut a, tr("Wallpaper"), "");
            a.cut_top(4.0);
            let foot = a.cut_bottom(34.0);
            a.cut_bottom(10.0);
            ui.button(foot, None, tr("Personalisation"), Kind::Normal, Act::Url("ms-settings:personalization-background".into()));
            ui.out.body = Some((a, st.wallpapers.len().div_ceil(3) as f32 * 88.0));
        }
        Island::Apps => {
            let tasks = st.tasks_on(ui.ctx.monitor);
            let rest = &tasks[ui.ctx.apps.min(tasks.len())..];
            for (n, t) in rest.iter().enumerate() {
                let r = rect(12.0 + (n % 5) as f32 * 84.0, 12.0 + (n / 5) as f32 * 86.0, 84.0, 86.0).inset(2.0, 2.0);
                let folder = st.folder(&t.id, ui.ctx.monitor).is_some();
                let name = if folder { tr("Folder").into() } else { st.app_name(&t.id) };
                let s = ui.spot(r, &name, 14.0, Act::App(t.id.clone()));
                s.alt = Act::Open(What::Menu(Menu::App(t.id.clone())));
                if folder {
                    s.act = Act::Open(What::Menu(Menu::Folder(t.id.clone())));
                    s.alt = s.act.clone();
                }
                let icon = rect(r.cx() - 18.0, r.y + 12.0, 36.0, 36.0);
                if folder {
                    ui.p.icon(g::FOLDER, icon, 32., c.warn);
                } else {
                    ui.picture(&IconRef::App(t.id.clone()), icon);
                }
                if let Some((progress, col)) = task_ring(st, t) {
                    download_ring(ui.p, &c, icon.inset(-3., -3.), progress, col);
                }
                if let Some(count) = task_count(st, t) {
                    draw_count(ui.p, &c, icon, count);
                }
                ui.center(&name, rect(r.x + 4.0, r.bottom() - 26.0, r.w - 8.0, 18.0), 11.5, 400, c.text);
                if !t.windows.is_empty() {
                    let col = if st.alert(t) { c.warn } else { c.accent };
                    ui.p.fill(rect(r.cx() - 3.0, r.y + 51.0, 6.0, 3.0), 1.5, col);
                }
            }
        }
        _ => {}
    }
}

fn big(ui: &mut Ui, a: &mut Rect, v: f32, what: &str) {
    let c = ui.c;
    let r = a.cut_top(80.0);
    a.cut_top(12.0);
    ui.card(r);
    let mut q = r.inset(16.0, 0.0);
    let ring = q.cut_left(56.0);
    ui.p.ring(ring.cx(), ring.cy(), 24.0, 6.0, v, load_color(&c, v), c.track);
    q.cut_left(16.0);
    ui.text(&percent(v), rect(q.x, q.cy() - 25.0, q.w, 32.0), 26.0, 600, c.text);
    ui.text(what, rect(q.x, q.cy() + 7.0, q.w, 18.0), 12.5, 400, c.dim);
}

/// Small loads with a digit after the point, or everything would be 0%.
fn share(v: f32) -> String {
    let p = v * 100.0;
    let s = if p < 9.95 { format!("{p:.1}") } else { format!("{p:.0}") };
    smooth_core::i18n::percent(if smooth_core::i18n::decimal_comma() { s.replace('.', ",") } else { s })
}
fn history_value(st: &State) -> (&smooth_platform::stats::Stats, String) {
    let Some(s) = st.history_cursor.and_then(|i| st.history.iter().rev().nth(i)) else {
        return (&st.stats, String::new());
    };
    let t = s.at.rem_euclid(DAY);
    (s, format!("{:02}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60))
}

fn history_plot(ui: &mut Ui, r: Rect) {
    ui.out.history = Some(r);
    if let Some(i) = ui.st.history_cursor.filter(|&i| i < ui.st.history.len()) {
        let x = r.right() - i as f32 * r.w / (HISTORY - 1) as f32;
        ui.p.fill(rect(x - 0.75, r.y, 1.5, r.h), 0.75, ui.c.dim);
    }
}

fn series(ui: &Ui, r: Rect, color: smooth_core::color::Color, fill: bool, value: impl Fn(&smooth_platform::stats::Stats) -> Option<f32>) {
    let step = r.w / (HISTORY - 1) as f32;
    let mut line = Vec::with_capacity(HISTORY);
    // Keep unavailable readings as gaps rather than drawing a fall to zero.
    for (i, s) in ui.st.history.iter().rev().enumerate().rev() {
        let Some(v) = value(s) else { continue };
        let x = r.right() - i as f32 * step;
        line.push(v);
        if ui.st.history_cursor == Some(i) {
            ui.p.circle(x, r.bottom() - v.clamp(0.0, 1.0) * r.h, 4.0, color);
        }
        if i == 0 || value(&ui.st.history[ui.st.history.len() - i]).is_none() {
            let w = (line.len() - 1) as f32 * step;
            ui.p.chart(rect(x - w, r.y, w, r.h), &line, 2.0, color, fill);
            line.clear();
        }
    }
}

fn top(ui: &mut Ui, mut a: Rect, memory: bool) {
    let (st, c) = (ui.st, ui.c);
    ui.text(if memory { tr("Takes the most memory") } else { tr("Works the hardest") }, a.cut_top(28.0), 12.5, 600, c.dim);
    a.cut_top(6.0);
    for p in st.top.iter().take(TOP.min((a.h / 38.0) as usize)) {
        let mut r = a.cut_top(38.0);
        ui.picture(&IconRef::App(p.exe.clone()), r.cut_left(26.0).center(24.0, 24.0));
        r.cut_left(10.0);
        ui.right(&if memory { bytes(p.memory) } else { share(p.cpu) }, r.cut_right(74.0), 12.5, 600, c.text);
        ui.text(&st.app_name(&p.exe), r, 13.0, 400, c.text);
    }
}

fn printers(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let list = &st.cfg.bar.printers;
    let m = &st.printers;
    let settings = Act::Open(What::Settings(Page::Printers));
    let mut head = a.cut_top(32.0);
    if list.is_empty() {
        ui.text(tr("3D printers"), head, 16.0, 600, c.text);
        ui.text(tr("Every 30 s, every 5 s while open"), a.cut_top(34.0), 13.0, 400, c.dim);
        ui.button(a.cut_bottom(38.0), Some(g::PRINTER), tr("Add a printer"), Kind::Primary, settings);
        return;
    }
    let i = m.selected.min(list.len() - 1);
    ui.icon_button(head.cut_right(32.0), g::SETTINGS, tr("Settings"), settings);
    ui.icon_button(head.cut_right(32.0), g::REFRESH, tr("Refresh"), Act::RefreshPrinters);
    if list.len() > 1 {
        ui.icon_button(head.cut_right(32.0), g::RIGHT, tr("Next"), Act::SelectPrinter((i + 1) % list.len()));
        ui.center(&format!("{}/{}", i + 1, list.len()), head.cut_right(34.0), 12.5, 500, c.dim);
        ui.icon_button(head.cut_right(32.0), g::LEFT, tr("Previous"), Act::SelectPrinter((i + list.len() - 1) % list.len()));
    }
    ui.p.icon(g::PRINTER, head.cut_left(20.), 18., c.text);
    head.cut_left(8.);
    ui.text(&list[i].name, head, 16.0, 600, c.text);
    if list.len() > 1 && a.h > 350. {
        a.cut_top(10.);
        let mut row = a.cut_top(52.);
        let width = (row.w + 6.) / list.len().min(3) as f32;
        let start = i.saturating_sub(1).min(list.len().saturating_sub(3));
        for (j, p) in list.iter().enumerate().skip(start).take(3) {
            let tile = row.cut_left(width - 6.);
            row.cut_left(6.);
            let active = j == i;
            ui.p.fill(tile, 12., if active { c.accent.alpha(0.16) } else { c.card });
            if active {
                ui.p.stroke(tile.inset(0.5, 0.5), 12., 1., c.accent);
            }
            let mut inside = tile.inset(10., 5.);
            ui.text(&p.name, inside.cut_top(21.), 12.5, 600, c.text);
            let status = if m.failed(j) { tr("Error").to_owned() } else { m.reports.get(&j).and_then(|r| r.progress).map(percent).unwrap_or_else(|| m.label(j).to_string()) };
            ui.p.circle(
                inside.x + 3.,
                inside.cy(),
                3.,
                if m.failed(j) {
                    c.bad
                } else if m.reports.contains_key(&j) {
                    c.good
                } else {
                    c.dim
                },
            );
            inside.cut_left(11.);
            ui.text(&status, inside, 11.5, 500, c.dim);
            let spot = ui.spot(tile, &p.name, 12., Act::SelectPrinter(j));
            spot.role = Role::Radio(active);
            spot.detail = if m.failed(j) { m.label(j).to_string() } else { status };
        }
    }
    a.cut_top(12.0);
    let card = a.cut_top(128.0);
    ui.card(card);
    let mut q = card.inset(14.0, 12.0);
    let report = m.reports.get(&i);
    let col = if m.failed(i) {
        c.bad
    } else if report.is_none() {
        c.dim
    } else {
        c.good
    };
    if let Some(pic) = m.models.get(&i) {
        let area = q.cut_right(76.);
        ui.p.image_fit(pic, area.inset(4., 4.), 1.);
    }
    let mut line = q.cut_top(26.0);
    ui.p.circle(line.x + 4.0, line.cy(), 4.0, col);
    line.cut_left(14.0);
    if let Some(v) = report.and_then(|r| r.progress) {
        ui.right(&percent(v), line.cut_right(76.0), 18.0, 600, c.text);
        let bar = rect(q.x, q.bottom() - 7.0, q.w, 7.0);
        ui.p.fill(bar, 3.5, c.track);
        if v > 0.0 {
            ui.p.fill(rect(bar.x, bar.y, bar.w * v, bar.h), 3.5, c.accent);
        }
    }
    ui.text(m.label(i), line, 14.0, 600, c.text);
    if let Some(r) = report {
        if m.confirm && r.can_home {
            let mut buttons = q.cut_bottom(32.);
            ui.para(tr("Clear the bed and keep away from moving parts."), q, 12.5, c.text);
            ui.button(buttons.cut_right(168.), None, tr("Home XYZ"), Kind::Primary, Act::HomePrinter(i));
            buttons.cut_right(8.);
            ui.button(buttons, None, tr("Cancel"), Kind::Normal, Act::ConfirmHome(false));
        } else if m.failed(i) {
            ui.para(if r.detail.is_empty() { &list[i].url } else { &r.detail }, q, 12.5, c.dim);
        } else {
            ui.text(if r.detail.is_empty() { &list[i].url } else { &r.detail }, q.cut_top(25.0), 13.0, 400, c.dim);
            if m.homing.is_some_and(|(j, _)| j == i) {
                ui.text(tr("Homing…"), q, 13., 500, c.dim);
            } else if r.can_home && m.homing.is_none() {
                let mut actions = q.cut_bottom(34.);
                ui.button(actions.cut_left(148.), Some(g::HOME), tr("Home XYZ"), Kind::Normal, Act::ConfirmHome(true));
                actions.cut_left(10.);
                if let Some((_, message)) = m.feedback.filter(|(j, _)| *j == i) {
                    ui.para(message, actions, 11.5, c.dim);
                }
            } else if r.remaining.is_some() || r.model.layer.is_some() {
                if let Some(layer) = r.model.layer {
                    let total = r.model.total.map_or_else(|| "–".into(), |n| n.to_string());
                    ui.right(&format!("≡ {layer}/{total}"), q.cut_right(112.).cut_top(27.), 12.5, 600, c.text);
                }
                if let Some(t) = r.remaining {
                    let mut time = q.cut_top(27.0);
                    ui.p.icon(g::TIMER, time.cut_left(21.0), 13.0, c.dim);
                    ui.text(&format!("≈ {}", span(t)), time, 12.5, 500, c.dim);
                }
            }
        }
    }
    a.cut_top(10.);
    let heat = report.map(|r| r.heat).unwrap_or_default();
    let mut row = a.cut_top(58.);
    let width = (row.w + 6.) / 3.;
    for (name, value) in [tr("Nozzle"), tr("Print bed"), tr("Chamber")].into_iter().zip(heat) {
        let cell = row.cut_left(width - 6.);
        row.cut_left(6.);
        ui.p.fill(cell, 12., c.card);
        let mut text = cell.inset(10., 6.);
        ui.text(
            name,
            text.cut_top(20.),
            12.,
            500,
            if name == tr("Nozzle") {
                c.warn
            } else if name == tr("Print bed") {
                c.accent
            } else {
                c.dim
            },
        );
        let temperature = match (value.actual, value.target) {
            (Some(t), Some(goal)) if goal > 0. => format!("{t:.0} / {goal:.0}°C"),
            (Some(t), _) => format!("{t:.1}°C"),
            _ => "—".into(),
        };
        ui.text(&temperature, text, 13.5, 600, c.text);
    }
    a.cut_top(12.0);
    if let Some(data) = m.temperatures.get(&i).filter(|data| data.len() > 1 && a.h > 115.) {
        let area = a.cut_top(52.);
        ui.card(area);
        for (index, color) in [(0, c.warn), (1, c.accent)] {
            let points: Vec<_> = data.iter().filter_map(|s| s[index].map(|v| (v as f32 / 320.).clamp(0., 1.))).collect();
            ui.p.chart(area.inset(9., 6.), &points, 2., color, false);
        }
        a.cut_top(6.);
    }
    if a.h < 52. {
        return;
    }
    ui.card(a);
    if let Some(image) = &m.image {
        ui.p.image_fit(image, a.inset(8.0, 8.0), 1.0);
    } else {
        ui.p.icon(g::CAMERA, rect(a.x, a.cy() - 32.0, a.w, 26.0), 23.0, c.faint);
        ui.center(if m.busy() { tr("Connecting…") } else { tr("Camera unavailable") }, rect(a.x, a.cy() + 3.0, a.w, 24.0), 12.5, 400, c.dim);
    }
}

/// All but the days, and one of them.
const WEATHER: f32 = PAD * 2.0 + 64.0 + 8.0 + 46.0 + 10.0 + 92.0 + 10.0;
const FORECAST: f32 = 27.0;
fn forecast(st: &State, max: f32) -> usize {
    st.weather.as_ref().map_or(0, |w| w.days.len()).min(((max - WEATHER) / FORECAST) as usize)
}

fn weather(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let Some(w) = &st.weather else { return };
    let town = st.cfg.weather.town.as_ref().map_or("", |t| t.name.as_str());
    let mut h = a.cut_top(64.0);
    ui.p.text(sky_glyph(w.sky, w.day), h.cut_left(60.0), Ui::style(42.0, 400, c.text, smooth_compose::Align::Left));
    h.cut_left(8.0);
    ui.text(&degrees(st, w.temp), h.cut_left(84.0), 38.0, 600, c.text);
    ui.right(town, rect(h.x, h.y + 10.0, h.w, 22.0), 15.0, 600, c.text);
    ui.right(sky_name(w.sky), rect(h.x, h.y + 32.0, h.w, 18.0), 12.5, 400, c.dim);
    a.cut_top(8.0);
    let fahrenheit = st.cfg.weather.units == Units::Fahrenheit;
    let mut facts = vec![
        (tr("Feels like"), degrees(st, w.feels), c.dim),
        (tr("Wind"), format!("{:.0} {}", w.wind, tr("km/h")), c.dim),
        (tr("Humidity"), smooth_core::i18n::percent(w.humidity.round()), c.dim),
        (tr("UV index"), w.days.first().and_then(|d| d.uv).map_or("–".into(), |v| format!("{v:.0}")), c.dim),
    ];
    facts.extend(w.sun().map(|(rises, at)| (if rises { tr("Sunrise") } else { tr("Sunset") }, st.clock(at), c.dim)));
    if let Some(v) = w.air.map(|v| v[fahrenheit as usize]) {
        let (word, col) = [(tr("good"), c.dim), (tr("moderate"), c.dim), (tr("poor"), c.warn), (tr("very poor"), c.warn)][air_level(v, fahrenheit)];
        facts.push((tr("Air"), format!("{v:.0} {word}"), col));
    }
    // The longest of each column decides how wide it is.
    let wide = |ui: &Ui, n: usize| facts.iter().skip(n).step_by(3).map(|(l, v, _)| ui.p.measure(l, 12.0, 400) + 5.0 + ui.p.measure(v, 12.0, 600)).fold(0.0, f32::max).ceil() + 1.0;
    let cols = [0, 1, 2].map(|n| wide(ui, n));
    let gap = ((a.w - cols.iter().sum::<f32>()) / 2.0).clamp(6.0, 40.0);
    for row in facts.chunks(3) {
        let mut line = a.cut_top(23.0);
        for ((l, v, col), w) in row.iter().zip(cols) {
            let mut r = line.cut_left(w);
            line.cut_left(gap);
            let lw = ui.p.measure(l, 12.0, 400) + 5.0;
            ui.text(l, r.cut_left(lw), 12.0, 400, c.faint);
            ui.text(v, r, 12.0, 600, *col);
        }
    }
    a.cut_top(10.0);
    let hours = a.cut_top(92.0);
    ui.card(hours);
    let chance = |rain: f32| if rain >= 10.0 { smooth_core::i18n::percent(rain.round()) } else { String::new() };
    for (r, h) in hours.inset(8.0, 8.0).columns(7, 0.0).into_iter().zip(w.hours(st.forecast)) {
        ui.center(&st.clock(h.hour as i64 * 60), rect(r.x, r.y, r.w, 16.0), 10.8, 400, c.faint);
        ui.p.text(sky_glyph(h.sky, h.light), rect(r.x, r.y + 18.0, r.w, 24.0), Ui::style(17.0, 400, c.text, smooth_compose::Align::Center));
        ui.center(&degrees(st, h.temp), rect(r.x, r.y + 43.0, r.w, 18.0), 13.0, 600, c.text);
        ui.center(&chance(h.rain), rect(r.x, r.y + 61.0, r.w, 14.0), 10.5, 400, c.accent);
    }
    a.cut_top(10.0);
    let shown = &w.days[..((a.h / FORECAST + 0.5) as usize).min(w.days.len())];
    let (lo, hi) = shown.iter().fold((f32::MAX, f32::MIN), |m, d| (m.0.min(d.low), m.1.max(d.high)));
    for (n, d) in shown.iter().enumerate() {
        let mut r = a.cut_top(FORECAST);
        let name = if n == 0 { tr("Today").to_string() } else { capital(weekday(d.date.weekday())) };
        let row = rect(r.x - 8.0, r.y + 1.0, r.w + 16.0, r.h - 2.0);
        if n == st.forecast {
            ui.p.fill(row, 9.0, c.card);
        }
        ui.spot(row, &name, 9.0, Act::Forecast(n)).role = Role::Radio(n == st.forecast);
        ui.text(&name, r.cut_left(106.0), 13.0, 400, c.text);
        ui.p.text(sky_glyph(d.sky, true), r.cut_left(28.0), Ui::style(15.0, 400, c.text, smooth_compose::Align::Center));
        ui.right(&chance(d.rain), r.cut_left(36.0), 11.5, 400, c.accent);
        ui.right(&degrees(st, d.low), r.cut_left(36.0), 12.5, 400, c.dim);
        ui.right(&degrees(st, d.high), r.cut_right(36.0), 12.5, 600, c.text);
        let b = rect(r.x + 10.0, r.cy() - 2.5, r.w - 14.0, 5.0);
        let k = (hi - lo).max(1.0);
        ui.p.fill(b, 2.5, c.track);
        ui.p.fill_gradient(rect(b.x + b.w * (d.low - lo) / k, b.y, (b.w * (d.high - d.low) / k).max(5.0), 5.0), 2.5, &[(0.0, c.accent), (1.0, c.warn)], true);
    }
}
fn sky_name(s: smooth_core::feeds::Sky) -> &'static str {
    use smooth_core::feeds::Sky::*;
    match s {
        Clear => tr("Clear"),
        Partly => tr("Partly cloudy"),
        Cloudy => tr("Cloudy"),
        Fog => tr("Fog"),
        Rain => tr("Rain"),
        Snow => tr("Snow"),
        Storm => tr("Storm"),
    }
}

/// What a limit is on, in words.
pub fn window_name(w: &Window) -> String {
    match w.length / DAY {
        _ if !w.label.is_empty() => &w.label,
        _ if w.length == 0 => tr("Limit"),
        0 | 1 => tr("Session"),
        2..=10 => tr("Week"),
        _ => tr("Month"),
    }
    .to_string()
}
/// The accounts of the panel.
fn plans(st: &State) -> impl Iterator<Item = &Plan> {
    st.accounts.iter().zip(seats(&st.cfg.ai, &st.accounts)).filter(|x| x.1 != Seat::Hidden).map(|x| x.0)
}
const HEAD: f32 = 30.0;
const LIMIT: f32 = 44.0;
const LINE: f32 = 20.0;
/// The worst that is about to happen to an account.
fn trouble(p: &Plan, now: i64) -> Option<String> {
    let soon = p.windows.iter().filter(|w| w.used < 99.5).filter_map(|w| Some((w.runs_out(now)?, w)));
    soon.min_by_key(|s| s.0).map(|(s, w)| format!("{}: {}", window_name(w), tr("at this pace runs out in {}").replace("{}", &span(s))))
}
fn plan_height(p: &Plan, now: i64) -> f32 {
    let lines = trouble(p, now).is_some() as u8 + (p.spare > 0) as u8;
    26.0 + HEAD + p.windows.len() as f32 * LIMIT + lines as f32 * LINE + 10.0
}
fn plans_height(st: &State) -> f32 {
    plans(st).map(|p| plan_height(p, utc(st))).sum()
}

fn limits(ui: &mut Ui, mut a: Rect) {
    let st = ui.st;
    let gear = rect(a.right() - 26.0, a.y - 3.0, 30.0, 30.0);
    let what = if st.cfg.ai.count == Count::Left { tr("what is left") } else { tr("what is used") };
    let w = ui.p.measure(tr("AI limits"), 15.0, 600) + 9.0;
    ui.text(what, rect(a.x + w, a.y + 1.0, a.w - w - 30.0, 24.0), 12.5, 400, ui.c.faint);
    title(ui, &mut a, tr("AI limits"), "");
    ui.icon_button(gear, g::SETTINGS, tr("Settings"), Act::Open(What::Settings(Page::Ai)));
    a.cut_top(4.0);
    if plans(st).next().is_none() {
        let foot = a.cut_bottom(36.0);
        ui.empty(a, g::BOLT, tr("No numbers yet"), tr("Choose where they should come from"));
        ui.button(foot, None, tr("Choose sources"), Kind::Normal, Act::Open(What::Settings(Page::Ai)));
        return;
    }
    ui.out.body = Some((a, plans_height(st)));
}
fn plan(ui: &mut Ui, r: Rect, p: &Plan) {
    let (st, c, now) = (ui.st, ui.c, utc(ui.st));
    ui.card(r);
    let mut q = r.inset(15.0, 13.0);
    let mut h = q.cut_top(HEAD).inset(0.0, 1.0);
    h.h = 22.0;
    // The program of that service lends its icon, if it is here.
    let app = st.apps.iter().find(|a| a.name.eq_ignore_ascii_case(&p.maker)).or_else(|| st.apps.iter().find(|a| a.name.starts_with(&p.maker)));
    let icon = h.cut_left(22.0);
    match app {
        Some(a) => ui.picture(&IconRef::App(a.id.clone()), icon),
        None => letter(ui.p, &c, &p.maker, icon),
    }
    h.cut_left(9.0);
    if now - p.seen > 1800 {
        let old = tr("Last seen {} ago").replace("{}", &span(now - p.seen));
        let w = ui.p.measure(&old, 11.5, 400) + 4.0;
        ui.right(&old, h.cut_right(w), 11.5, 400, c.faint);
    }
    let w = ui.p.measure(&p.name, 14.0, 600).min(h.w) + 7.0;
    ui.text(&p.name, h.cut_left(w), 14.0, 600, c.text);
    if p.name != p.maker {
        ui.text(&p.maker, h, 12.0, 400, c.faint);
    }
    for w in &p.windows {
        let mut l = q.cut_top(LIMIT);
        let w = w.current(now);
        let v = w.used / 100.0;
        let shown = st.cfg.ai.shown(v);
        let mut t = l.cut_top(20.0);
        ui.right(&percent(shown), t.cut_right(42.0), 13.0, 600, if v > 0.8 { load_color(&c, v) } else { c.text });
        let left = w.resets_at - now;
        let when = match left {
            _ if w.resets_at == 0 => String::new(),
            1.. => tr("resets in {}").replace("{}", &span(left)),
            _ => tr("just reset").into(),
        };
        let long = ui.p.measure(&when, 12.0, 400) + 6.0;
        ui.right(&when, t.cut_right(long), 12.0, 400, c.faint);
        ui.text(&window_name(&w), t, 13.0, 400, c.dim);
        let bar = rect(l.x, l.y + 5.0, l.w, 7.0);
        ui.p.fill(bar, 3.5, load_track(&c, v));
        if shown > 0.0 {
            ui.p.fill(rect(bar.x, bar.y, (bar.w * shown.min(1.0)).max(7.0), 7.0), 3.5, load_color(&c, v));
        }
        // Where an even pace would be by now.
        if let Some(g) = w.gone(now) {
            let x = bar.x + bar.w * st.cfg.ai.shown(g);
            ui.p.fill(rect(x.clamp(bar.x + 1.0, bar.right() - 3.0), bar.y - 2.0, 2.0, 11.0), 1.0, c.text.alpha(0.55));
        }
    }
    if let Some(t) = trouble(p, now) {
        ui.text(&t, q.cut_top(LINE), 12.0, 400, c.warn);
    }
    if p.spare > 0 {
        ui.text(&plural(p.spare as u64, "reset left to use", "resets left to use"), q.cut_top(LINE), 12.0, 400, c.dim);
    }
}

fn github(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let user = &st.cfg.feeds.github;
    title(ui, &mut a, "GitHub", user);
    if user.is_empty() || st.github.is_empty() {
        ui.empty(rect(a.x, a.y, a.w, a.h - 46.0), g::CODE, if user.is_empty() { tr("Whose contributions?") } else { tr("Nothing to show yet") }, tr("Enter a user name in settings"));
        ui.button(a.cut_bottom(36.0), None, tr("Open settings"), Kind::Normal, Act::Open(What::Settings(Page::Feeds)));
        return;
    }
    let today = st.today();
    let sum = |n: i64| st.github.iter().filter(|d| d.0 > today.add(-n) && d.0 <= today).map(|d| d.2 as u64).sum::<u64>();
    let row = a.cut_top(56.0).columns(3, 8.0);
    for (r, (l, v)) in row.into_iter().zip([(tr("Today"), sum(1)), (tr("Week"), sum(7)), (tr("Streak"), streak(st, today))]) {
        ui.card(r);
        ui.text(&v.to_string(), rect(r.x + 13.0, r.y + 7.0, r.w - 20.0, 24.0), 18.0, 600, c.text);
        ui.text(l, rect(r.x + 13.0, r.y + 31.0, r.w - 20.0, 16.0), 11.5, 400, c.dim);
    }
    a.cut_top(12.0);
    let weeks = 24;
    let first = today.week_start(st.cfg.general.week_starts_monday).add(-(weeks - 1) * 7);
    let cell = (a.w + 3.0) / weeks as f32;
    for d in &st.github {
        let n = d.0.days() - first.days();
        if n >= 0 && d.0 <= today {
            ui.p.fill(rect(a.x + (n / 7) as f32 * cell, a.y + (n % 7) as f32 * cell, cell - 3.0, cell - 3.0), 3.4, level_color(&c, d.1));
        }
    }
    let area = rect(a.x, a.y, a.w, 7.0 * cell);
    ui.spot(area, tr("Open profile"), 6.0, Act::Url(format!("https://github.com/{user}"))).glow = None;
}
fn streak(st: &State, today: Date) -> u64 {
    let n = |d: Date| st.github.iter().find(|x| x.0 == d).map_or(0, |x| x.2);
    // Today does not break the streak until it is over.
    let start = if n(today) > 0 { 0 } else { 1 };
    (start..400i64).take_while(|i| n(today.add(-i)) > 0).count() as u64
}

fn screen(ui: &mut Ui, mut a: Rect) {
    let (st, c) = (ui.st, ui.c);
    let today = st.today();
    let day = today.add(st.screen_day);
    let mut h = a.cut_top(34.0);
    a.cut_top(6.0);
    if st.screen_day < 0 {
        ui.icon_button(h.cut_right(30.0).center(28.0, 28.0), g::RIGHT, tr("Next day"), Act::ScreenDay(st.screen_day + 1));
    } else {
        h.cut_right(30.0);
    }
    ui.icon_button(h.cut_right(30.0).center(28.0, 28.0), g::LEFT, tr("Previous day"), Act::ScreenDay(st.screen_day - 1));
    let name = match st.screen_day {
        0 => tr("Today").to_string(),
        -1 => tr("Yesterday").to_string(),
        _ => smooth_core::i18n::long_date(day),
    };
    ui.text(tr("Screen time"), h, 15.0, 600, c.text);
    let mut t = a.cut_top(60.0);
    ui.text(&span(st.screen.total(day)), rect(t.x, t.y, t.w, 34.0), 28.0, 600, c.text);
    ui.text(&name, rect(t.x, t.y + 35.0, t.w, 18.0), 12.5, 400, c.dim);
    t = a.cut_top(118.0);
    a.cut_top(8.0);
    let first = day.week_start(st.cfg.general.week_starts_monday);
    let week: Vec<_> = (0..7).map(|i| first.add(i)).collect();
    let max = week.iter().map(|d| st.screen.total(*d)).max().unwrap_or(0).max(3600) as f32;
    for (d, r) in week.into_iter().zip(t.columns(7, 8.0)) {
        let v = st.screen.total(d) as f32 / max;
        let bar = rect(r.x + 4.0, r.y, r.w - 8.0, r.h - 24.0);
        ui.p.fill(bar, 8.0, c.card);
        let q = rect(bar.x, bar.bottom() - (bar.h * v).max(if v > 0.0 { 8.0 } else { 0.0 }), bar.w, (bar.h * v).max(8.0));
        if v > 0.0 {
            ui.p.fill(q, 8.0, if d == day { c.accent } else { c.accent.alpha(0.38) });
        }
        ui.center(
            weekday_short(d.weekday()).trim_end_matches('.'),
            rect(r.x - 4.0, r.bottom() - 19.0, r.w + 8.0, 16.0),
            11.0,
            if d == day { 600 } else { 400 },
            if d == day { c.text } else { c.faint },
        );
        if d <= today {
            ui.spot(r, &format!("{}: {}", weekday(d.weekday()), span(st.screen.total(d))), 9.0, Act::ScreenDay(d.days() - today.days())).role = Role::Radio(d == day);
        }
    }
    let top = st.screen.top(day, 6);
    if top.is_empty() {
        ui.text(tr("Nothing recorded that day"), a.cut_top(38.0), 13.0, 400, c.faint);
    }
    for (id, s) in top {
        let mut r = a.cut_top(38.0);
        ui.picture(&IconRef::App(id.clone()), r.cut_left(26.0).center(24.0, 24.0));
        r.cut_left(10.0);
        ui.right(&span(s), r.cut_right(74.0), 12.5, 600, c.text);
        ui.text(&st.app_name(&id), r, 13.0, 400, c.text);
    }
}

/// A preview represents the whole app. Never guess between two sessions or use the current player as a fallback.
fn preview_player<'a>(st: &'a State, id: &str) -> Option<&'a Player> {
    if !st.cfg.home.media || st.players.is_empty() {
        return None;
    }
    let windows = st.wins.iter().filter_map(|w| Some((st.owner.get(&w.hwnd)?.as_str(), w.aumid.as_str(), w.exe.as_str())));
    let mut matches = st.players.iter().filter(|p| smooth_core::tasks::media_owner(&p.app, windows.clone()) == Some(id));
    let p = matches.next()?;
    (matches.next().is_none() && (p.can_prev || p.can_play_pause || p.can_next)).then_some(p)
}

/// All windows of one app, as live pictures.
fn app_windows(ui: &mut Ui, id: &str) {
    let (st, c) = (ui.st, ui.c);
    let list = st.windows_on(id, ui.ctx.monitor);
    let mut area = ui.p.area();
    let player = preview_player(st, id);
    if let Some(p) = player {
        let keys = area.cut_bottom(TRANSPORT).offset(0.0, -10.0);
        let cmd = |b| Cmd::Preview(p.key, b);
        let toggle = if p.playing { Button::Pause } else { Button::Play };
        super::home::transport_keys(ui, keys, p.playing, p.can_prev.then(|| cmd(Button::Previous)), p.can_play_pause.then(|| cmd(toggle)), p.can_next.then(|| cmd(Button::Next)));
    }
    let rows = list.len().div_ceil(4).max(1);
    let step = ((area.h - 20.0) / rows as f32).min(176.0);
    for (n, w) in list.iter().enumerate() {
        let r = rect(13.0 + (n % 4) as f32 * 236.0, 13.0 + (n / 4) as f32 * step, PREVIEW.0, step - 6.0);
        let on = w.hwnd == st.active;
        if on {
            ui.p.fill(r, 15.0, c.accent.alpha(0.18));
        }
        ui.spot(r, &w.title, 15.0, Act::Window(w.hwnd)).role = Role::Radio(on);
        preview(ui, w, r, true, player);
    }
}
/// The name of a window and what it looks like now. `closes`: with a button for that.
fn preview(ui: &mut Ui, w: &Win, r: Rect, closes: bool, player: Option<&Player>) {
    let mut h = rect(r.x + 10.0, r.y + 4.0, r.w - 14.0, 28.0);
    let x = h.cut_right(26.0);
    if closes {
        ui.icon_button(x.center(24.0, 24.0), g::CLOSE, &format!("{} {}", tr("Close"), w.title), Act::CloseWindow(w.hwnd));
    }
    ui.text(&w.title, h, 12.0, 400, ui.c.text);
    let shot = rect(r.x + 8.0, r.y + 34.0, r.w - 16.0, r.h - 42.0);
    if shot.h <= 0.0 {
        return;
    }
    ui.p.fill(shot, 9.0, ui.c.card);
    if !w.minimized {
        ui.out.thumbs.push((w.hwnd, shot));
    } else if let Some(id) = ui.st.owner.get(&w.hwnd) {
        if let (Some(p), Some(t), Some(cover)) = (player, &ui.st.track, &ui.st.cover) {
            if shot.h > 24.0 && p.app.eq_ignore_ascii_case(&t.app) {
                let side = (shot.h - 16.0).min(104.0);
                let tint = music_color(ui.st);
                ui.p.fill_gradient(shot, 9.0, &[(0.0, tint.alpha(0.26)), (1.0, tint.alpha(0.08))], true);
                ui.p.image(&cover.1, shot.center(side, side), 10.0, 1.0);
                return;
            }
        }
        ui.picture(&IconRef::App(id.clone()), shot.center(40.0, 40.0));
    }
}

pub fn body(ui: &mut Ui, w: &What) {
    let st = ui.st;
    let mut a = ui.p.area();
    if *w == What::Widget(Island::Batteries) {
        let c = ui.c;
        for d in &st.net.batteries {
            let r = a.cut_top(62.).inset(0., 3.);
            ui.card(r);
            let mut q = r.inset(12., 0.);
            let color = if d.low() {
                c.bad
            } else if d.level <= 30 {
                c.warn
            } else {
                c.good
            };
            ui.p.icon(super::bar::device_icon(d), q.cut_left(26.), 19., color);
            q.cut_left(10.);
            let label = super::bar::device_level(d);
            ui.right(&label, q.cut_right(61.), 13., 600, color);
            q.cut_top(8.);
            ui.text(&d.name, q.cut_top(23.), 13., 600, c.text);
            q.cut_top(6.);
            let line = q.cut_top(5.);
            ui.p.fill(line, 2.5, c.track);
            if d.level > 0 {
                ui.p.fill(rect(line.x, line.y, line.w * d.level as f32 / 100., 5.), 2.5, color);
            }
            ui.spot(r, &format!("{} · {}", d.name, label), 12., Act::Open(What::Quick(Quick::Bluetooth)));
        }
        return;
    }
    if *w == What::Widget(Island::Ai) {
        let all: Vec<_> = plans(st).cloned().collect();
        for p in &all {
            let r = a.cut_top(plan_height(p, utc(st)));
            plan(ui, rect(r.x, r.y, r.w, r.h - 10.0), p);
        }
        return;
    }
    if *w != What::Widget(Island::Wallpaper) {
        return;
    }
    for row in st.wallpapers.chunks(3) {
        for (p, r) in row.iter().zip(a.cut_top(88.0).columns(3, 8.0)) {
            let r = rect(r.x, r.y, r.w, r.h - 8.0);
            match st.icon(&format!("wall:{p}")) {
                Some(b) => ui.p.image(&b, r, 12.0, 1.0),
                None => ui.p.fill(r, 12.0, ui.c.card),
            }
            let name = smooth_platform::util::file_stem(p);
            ui.spot(r, &name, 12.0, Act::Wallpaper(p.clone()));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::tests::Easel;
    use smooth_core::feeds::{Day, Sky, Weather};

    #[test]
    fn the_weather_fits_and_each_day_can_be_chosen() {
        let easel = Easel::new();
        let mut st = example();
        let first = Date::new(2026, 12, 24);
        let day = |i| Day { date: first.add(i), low: -20.0, high: 30.0, sky: Sky::Rain, rain: 100.0, uv: None, sun: None };
        let days: Vec<_> = (0..7).map(day).collect();
        st.weather = Some(Weather { at: (first, 0), temp: 1.0, feels: 1.0, wind: 1.0, humidity: 1.0, sky: Sky::Rain, day: true, air: None, hours: vec![], days });
        for (h, n) in [(1080.0, 7), (540.0, 6), (480.0, 4)] {
            let ctx = Ctx { apps: 10, monitor: 1, w: 960.0, h };
            let (w, tall) = easel.size(&st, ctx, &What::Weather);
            let days: Vec<_> = easel.draw(&st, ctx, (w, tall), |ui| draw(ui, &What::Weather)).spots.into_iter().filter(|s| matches!(s.act, Act::Forecast(_))).collect();
            assert_eq!(days.len(), n, "on {h}");
            assert!(tall <= h - 24.0 && days.iter().all(|d| d.r.bottom() <= tall - super::super::bar::NAV - PAD + 1.0));
        }
    }

    fn example() -> State {
        let mut st = State::new(Default::default(), smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None });
        st.owner.insert(1, "Player".into());
        st.wins.push(Win { hwnd: 1, title: "Other.exe".into(), aumid: "Player.Id".into(), exe: r"C:\Apps\Player.exe".into(), pid: 1, minimized: false, monitor: 1 });
        for (key, app) in [(1, "Other.exe"), (2, "player.EXE")] {
            st.players.push(Player { key, app: app.into(), playing: key == 1, can_play_pause: true, can_prev: false, can_next: false });
        }
        st
    }

    #[test]
    fn history_shows_the_time_of_the_actual_reading() {
        let mut st = example();
        for at in [3661, 3663, 3664] {
            st.history.push_back(smooth_platform::stats::Stats { at, cpu: 0.3, gpu: Some(0.2), ..Default::default() });
        }
        st.history_cursor = Some(2);
        let (s, time) = history_value(&st);
        assert_eq!(time, "01:01:01");
        assert_eq!((s.cpu, s.gpu, s.temperature), (0.3, Some(0.2), None));
        st.history_cursor = Some(3);
        assert!(history_value(&st).1.is_empty());
    }
    #[test]
    fn shared_executable_does_not_target_another_profile() {
        let mut st = example();
        st.owner.insert(2, "Work".into());
        st.wins.push(Win { hwnd: 2, aumid: "Work.Id".into(), ..st.wins[0].clone() });
        assert!(preview_player(&st, "Player").is_none());
        assert!(preview_player(&st, "Work").is_none());
        st.players[1].app = "Work.Id".into();
        assert!(preview_player(&st, "Player").is_none());
        assert_eq!(preview_player(&st, "Work").unwrap().key, 2);
    }

    #[test]
    fn preview_targets_the_owner_even_when_paused() {
        let mut st = example();
        assert_eq!(preview_player(&st, "Player").unwrap().key, 2);
        assert!(preview_player(&st, "Unrelated").is_none());
        for name in ["PLAYER.ID", "player", r"C:\Apps\Player.exe"] {
            st.players[1].app = name.into();
            assert_eq!(preview_player(&st, "Player").unwrap().key, 2);
        }
        st.players.pop();
        assert!(preview_player(&st, "Player").is_none());
    }

    #[test]
    fn preview_has_no_controls_for_ambiguous_disabled_or_read_only_sessions() {
        let mut st = example();
        st.players[0].app = "Player.exe".into();
        assert!(preview_player(&st, "Player").is_none());
        st.players.pop();
        st.cfg.home.media = false;
        assert!(preview_player(&st, "Player").is_none());
        st.cfg.home.media = true;
        st.players[0].can_play_pause = false;
        assert!(preview_player(&st, "Player").is_none());
        st.players[0].can_next = true;
        assert!(preview_player(&st, "Player").is_some());
    }

    #[test]
    fn preview_reserves_one_row_per_app_and_respects_screen_height() {
        let mut st = example();
        let mut ctx = Ctx { w: 1366.0, h: 768.0, monitor: 1, apps: 1 };
        let what = What::Windows("Player".into());
        let height = size(&st, ctx, &what).1;
        st.cfg.home.media = false;
        assert_eq!(height, size(&st, ctx, &what).1 + TRANSPORT);
        st.cfg.home.media = true;
        ctx.h = 300.0;
        assert_eq!(size(&st, ctx, &what).1, 210.0);
    }
}
