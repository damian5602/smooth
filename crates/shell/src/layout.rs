//! Where the islands of one screen go.
use crate::state::State;
use crate::ui::Ctx;
use crate::views::bar;
use smooth_compose::painter::Shared;
use smooth_core::config::{Edge, Island};
use smooth_core::layout::{fit_apps, grow, grow_free, pos_to_x, row, settle_segment, Item, Placed};
use smooth_core::{rect, Rect};
use std::cmp::Ordering;

pub const GAP: f32 = 8.0;
pub const MARGIN: f32 = 8.0;
/// The strip kept free for the bar.
pub const STRIP: f32 = bar::PILL_H + MARGIN * 2.0 - 4.0;

/// Places in units of the interface, on a screen of `w`×`h` such units. Fills in `ctx.apps`.
/// `grown`: an island that has turned into a panel of that size; the others make room for it.
pub fn islands(st: &State, sh: &Shared, ctx: &mut Ctx, grown: Option<(Island, (f32, f32))>) -> Vec<(Island, Rect)> {
    let notch = st.notch_on(ctx.monitor);
    let row_panel = grown.filter(|(i, _)| !notch || *i != Island::Pill);
    let mut placed = if st.cfg.bar.free_layout { free_placed(st, sh, ctx, row_panel) } else { classic_placed(st, sh, ctx, row_panel) };
    // With an expanded panel the meter must fit the existing slot. In particular,
    // the tray would otherwise move the whole row back to keep its switches still.
    if !notch && grown.is_none() && volume_slot(st, *ctx).is_some() {
        fit_volume(&mut placed, bar::size(st, sh, *ctx, Island::Pill).0, ctx.w);
    }
    let bottom = st.cfg.bar.edge == Edge::Bottom;
    let line = if bottom { ctx.h - MARGIN - bar::PILL_H / 2.0 } else { MARGIN + bar::PILL_H / 2.0 };
    let place = |p: Placed<Island>| {
        let rest = if p.kind == Island::Pill { bar::PILL_H } else { bar::H };
        let h = match grown {
            Some((i, s)) if i == p.kind => s.1,
            _ if p.kind == Island::Pill => bar::pill_height(st),
            _ => bar::H,
        };
        // Panels grow away from the edge.
        (p.kind, rect(p.x, if bottom { line + rest / 2.0 - h } else { line - rest / 2.0 }, p.w, h))
    };
    if !notch {
        return placed.into_iter().map(place).collect();
    }

    // The top drop occupies no space on a bottom bar, including during volume changes.
    let (w, h) = match grown {
        Some((Island::Pill, size)) => size,
        _ => bar::size(st, sh, *ctx, Island::Pill),
    };
    let w = w.min((ctx.w - 2. * MARGIN).max(1.));
    let x = ((ctx.w - w) * 0.5).round();
    let y = if matches!(grown, Some((Island::Pill, _))) { MARGIN } else { 0. };
    let drop = rect(x, y, w, h);
    let mut lower = false;
    if !bottom {
        // Preserve manual positions and only move neighbours that touch the notch.
        let at = placed.partition_point(|p| p.x + p.w / 2. < ctx.w / 2.);
        placed.insert(at, Placed { kind: Island::Pill, x, w });
        let shifted = grow_free(&placed, Island::Pill, w, ctx.w, GAP, MARGIN);
        lower = placed.iter().any(|p| (p.kind == Island::Apps || row_panel.is_some_and(|(i, _)| i == p.kind)) && !shifted.iter().any(|q| q.kind == p.kind));
        if !lower {
            placed = shifted;
        }
        placed.retain(|p| p.kind != Island::Pill);
    }
    let mut result: Vec<_> = placed.into_iter().map(place).collect();
    if lower {
        for (_, r) in &mut result {
            r.y += drop.bottom() + GAP;
        }
    }
    result.push((Island::Pill, drop));
    result
}

fn volume_slot(st: &State, ctx: Ctx) -> Option<f32> {
    let width = *st.app_volume_widths.get(&ctx.monitor)?;
    (st.app_volume.is_some() && st.volume_until.is_some_and(|t| t > std::time::Instant::now()) && !st.update.busy()).then_some(width)
}

// Keep the edge facing the app icons fixed. Only push neighbours on the far side,
// using up custom gaps first and shortening the meter before losing any island.
fn fit_volume(row: &mut [Placed<Island>], desired: f32, width: f32) {
    let Some(at) = row.iter().position(|p| p.kind == Island::Pill) else { return };
    let Some(apps) = row.iter().position(|p| p.kind == Island::Apps) else { return };
    let (left, rest) = row.split_at_mut(at);
    let (pill, right) = rest.split_first_mut().unwrap();
    let occupied = |items: &[Placed<Island>]| MARGIN + items.iter().map(|p| p.w + GAP).sum::<f32>();
    if at < apps {
        let end = pill.x + pill.w;
        pill.w = desired.min((end - occupied(left)).max(pill.w));
        pill.x = end - pill.w;
        let mut limit = pill.x;
        for p in left.iter_mut().rev() {
            p.x = p.x.min(limit - GAP - p.w);
            limit = p.x;
        }
    } else {
        pill.w = desired.min((width - occupied(right) - pill.x).floor().max(pill.w));
        let mut limit = pill.x + pill.w;
        for p in right {
            p.x = p.x.max(limit + GAP);
            limit = p.x + p.w;
        }
    }
}

fn app_padding(st: &State) -> f32 {
    10.0 + st.game_status.width() + st.cs2.map_or(0., |_| st.cs2_status.width()) + bar::SLOT * if st.cfg.bar.task_view { 2.0 } else { 1.0 }
}

fn island_width(st: &State, sh: &Shared, ctx: Ctx, kind: Island, open: Option<Island>) -> Option<f32> {
    if kind == Island::Apps {
        return Some(0.0);
    }
    if kind == Island::Printers && open != Some(kind) && st.cfg.bar.hide_offline_printers && !st.printers.connected(st.cfg.bar.printers.len()) {
        return None;
    }
    if kind == Island::Pill {
        if st.notch_on(ctx.monitor) {
            return None;
        }
        if let Some(width) = volume_slot(st, ctx) {
            return Some(width);
        }
    }
    let w = bar::size(st, sh, ctx, kind).0;
    (kind != Island::Tray || w > 0.0).then_some(w)
}

fn classic_placed(st: &State, sh: &Shared, ctx: &mut Ctx, grown: Option<(Island, (f32, f32))>) -> Vec<Placed<Island>> {
    let order = st.islands_on(ctx.monitor).collect::<Vec<_>>();
    let mid = order.iter().position(|i| *i == Island::Pill).unwrap_or(0);
    let open = grown.map(|g| g.0);
    let mut items: Vec<_> = order.iter().filter_map(|&kind| Some(Item { kind, w: island_width(st, sh, *ctx, kind, open)? })).collect();
    // The apps take what the others leave.
    let n = st.tasks_on(ctx.monitor).len();
    loop {
        let others: f32 = items.iter().filter(|i| i.kind != Island::Apps).map(|i| i.w + GAP).sum();
        let (least, room) = (app_padding(st), ctx.w - MARGIN * 2.0 - others);
        ctx.apps = fit_apps(n, bar::SLOT, least, room);
        if ctx.apps >= n.min(4) && room >= least {
            break;
        }
        // Too tight: apps matter more than the widgets, and those furthest from the pill go first.
        let far = |i: &Item<Island>| order.iter().position(|o| *o == i.kind).unwrap_or(mid).abs_diff(mid);
        let Some(out) = items.iter().filter(|i| !i.kind.fixed() && grown.is_none_or(|(owner, _)| i.kind != owner)).max_by_key(|i| far(i)).map(|i| i.kind) else { break };
        items.retain(|i| i.kind != out);
    }
    for i in items.iter_mut().filter(|i| i.kind == Island::Apps) {
        i.w = bar::size(st, sh, *ctx, Island::Apps).0;
    }
    // At the end of the row, the button for the desktop goes to the corner, where Windows has its own. The rest stays in the middle.
    let corner = items.pop_if(|i| i.kind == Island::ShowDesktop).map(|i| Placed { kind: i.kind, x: (ctx.w - MARGIN - i.w).floor(), w: i.w });
    let mut placed = row(&items, ctx.w, GAP);
    let corner = corner.filter(|c| {
        let room = placed.last().is_none_or(|p| p.x + p.w + GAP <= c.x);
        if !room {
            items.push(Item { kind: c.kind, w: c.w });
            placed = row(&items, ctx.w, GAP);
        }
        room
    });
    if let Some((i, s)) = grown {
        // A panel stays over its island, and one from the side opens away from the pill.
        let at = order.iter().position(|o| *o == i).unwrap_or(mid);
        let hold = match at.cmp(&mid) {
            Ordering::Less => 1.0,
            Ordering::Equal => 0.5,
            Ordering::Greater => 0.0,
        };
        placed = grow(&placed, i, s.0, hold, ctx.w, GAP, MARGIN);
    }
    // Like everything next to a panel, it leaves when there is no room for both.
    placed.extend(corner.filter(|c| placed.last().is_none_or(|p| p.x + p.w + GAP <= c.x)));
    placed
}

fn free_placed(st: &State, sh: &Shared, ctx: &mut Ctx, grown: Option<(Island, (f32, f32))>) -> Vec<Placed<Island>> {
    let order = st.islands_on(ctx.monitor).collect::<Vec<_>>();
    let positions = &st.cfg.bar.positions;
    let apps_idx = order.iter().position(|i| *i == Island::Apps).unwrap_or(order.len() / 2);
    let open = grown.map(|g| g.0);
    let desktop_last = order.last() == Some(&Island::ShowDesktop);

    let mut items: Vec<(Island, f32, usize, bool)> = order
        .iter()
        .enumerate()
        .filter_map(|(idx, &kind)| {
            let w = island_width(st, sh, *ctx, kind, open)?;
            let is_left = if kind == Island::Apps {
                false
            } else if let Some(&t) = positions.get(&kind) {
                let dx = pos_to_x(t, w, ctx.w, MARGIN);
                dx + w / 2.0 <= ctx.w / 2.0
            } else if kind == Island::ShowDesktop && desktop_last {
                false
            } else {
                idx < apps_idx
            };
            Some((kind, w, idx, is_left))
        })
        .collect();

    let side_width = |items: &[(Island, f32, usize, bool)], left: bool| -> f32 {
        let mut count = 0usize;
        let mut sum = 0.0;
        for &(_, w, _, _) in items.iter().filter(|it| it.0 != Island::Apps && it.3 == left) {
            sum += w;
            count += 1;
        }
        if count == 0 {
            0.0
        } else {
            sum + GAP * (count - 1) as f32
        }
    };

    let n = st.tasks_on(ctx.monitor).len();
    let (mut left_need, mut right_need);
    loop {
        let left_w = side_width(&items, true);
        let right_w = side_width(&items, false);
        left_need = if left_w > 0.0 { left_w + GAP } else { 0.0 };
        right_need = if right_w > 0.0 { right_w + GAP } else { 0.0 };
        let least = app_padding(st);
        let room = ctx.w - MARGIN * 2.0 - 2.0 * left_need.max(right_need);
        ctx.apps = fit_apps(n, bar::SLOT, least, room);
        if ctx.apps >= n.min(4) && room >= least {
            break;
        }
        let dist = |it: &(Island, f32, usize, bool)| -> f32 {
            if let Some(&t) = positions.get(&it.0) {
                (pos_to_x(t, it.1, ctx.w, MARGIN) + it.1 / 2.0 - ctx.w / 2.0).abs()
            } else {
                it.2.abs_diff(apps_idx) as f32 * 100.0
            }
        };
        let prefer_left = left_need >= right_need;
        let out = items.iter().filter(|it| !it.0.fixed() && open != Some(it.0) && it.3 == prefer_left).max_by(|a, b| dist(a).total_cmp(&dist(b))).map(|it| it.0);
        let Some(out) = out else { break };
        items.retain(|it| it.0 != out);
    }

    let apps_w = bar::size(st, sh, *ctx, Island::Apps).0;
    // If even the required islands cannot fit, use the normal compact layout without losing saved positions.
    if left_need + apps_w + right_need > ctx.w - 2.0 * MARGIN {
        return classic_placed(st, sh, ctx, grown);
    }
    let mut apps_x = ((ctx.w - apps_w) / 2.0).round().clamp(MARGIN, (ctx.w - MARGIN - apps_w).max(MARGIN));
    if left_need > apps_x - MARGIN || right_need > ctx.w - MARGIN - (apps_x + apps_w) {
        apps_x = apps_x.clamp(MARGIN + left_need, (ctx.w - MARGIN - right_need - apps_w).max(MARGIN)).round();
    }

    let mut left_items: Vec<(Island, f32, f32, usize)> = Vec::new();
    let mut right_items: Vec<(Island, f32, f32, usize)> = Vec::new();

    let mut left_cursor = apps_x - GAP;
    for &(kind, w, idx, is_left) in items.iter().rev() {
        if kind == Island::Apps || !is_left {
            continue;
        }
        let dx = if let Some(&t) = positions.get(&kind) {
            pos_to_x(t, w, ctx.w, MARGIN)
        } else {
            let x = (left_cursor - w).round();
            left_cursor = x - GAP;
            x
        };
        left_items.push((kind, dx, w, idx));
    }

    let mut right_cursor = apps_x + apps_w + GAP;
    for &(kind, w, idx, is_left) in &items {
        if kind == Island::Apps || is_left {
            continue;
        }
        let dx = if let Some(&t) = positions.get(&kind) {
            pos_to_x(t, w, ctx.w, MARGIN)
        } else if kind == Island::ShowDesktop && desktop_last {
            (ctx.w - MARGIN - w).floor()
        } else {
            let x = right_cursor.round();
            right_cursor = x + w + GAP;
            x
        };
        right_items.push((kind, dx, w, idx));
    }

    left_items.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.3.cmp(&b.3)));
    right_items.sort_by(|a, b| a.1.total_cmp(&b.1).then(a.3.cmp(&b.3)));

    let left_raw: Vec<_> = left_items.into_iter().map(|(k, dx, w, _)| (k, dx, w)).collect();
    let right_raw: Vec<_> = right_items.into_iter().map(|(k, dx, w, _)| (k, dx, w)).collect();

    let left_placed = settle_segment(&left_raw, MARGIN, (apps_x - GAP).max(MARGIN), GAP);
    let right_placed = settle_segment(&right_raw, (apps_x + apps_w + GAP).min(ctx.w - MARGIN), ctx.w - MARGIN, GAP);

    let mut placed = Vec::with_capacity(left_placed.len() + 1 + right_placed.len());
    placed.extend(left_placed);
    placed.push(Placed { kind: Island::Apps, x: apps_x, w: apps_w });
    placed.extend(right_placed);

    if let Some((i, s)) = grown {
        placed = grow_free(&placed, i, s.0, ctx.w, GAP, MARGIN);
    }
    placed
}

/// Keep the whole row clear, even when a notification makes the pill taller.
pub fn popover(st: &State, ctx: Ctx, from: Rect, size: (f32, f32)) -> Rect {
    let gap = if st.cfg.bar.magnify { 16.0 } else { 10.0 };
    let inset = MARGIN + bar::pill_height(st) + gap;
    let w = size.0.min((ctx.w - 2.0 * MARGIN).max(1.0));
    let h = size.1.min((ctx.h - inset - MARGIN).max(1.0));
    let x = (from.cx() - w / 2.0).clamp(MARGIN, (ctx.w - w - MARGIN).max(MARGIN));
    let y = if st.cfg.bar.edge == Edge::Bottom && !(st.notch_on(ctx.monitor) && from.cy() < ctx.h / 2.) { ctx.h - inset - h } else { inset };
    rect(x, y, w, h)
}

/// A panel of size `s` that floats next to `from`, away from the edge.
pub fn above(st: &State, ctx: Ctx, from: Rect, s: (f32, f32), gap: f32) -> Rect {
    let x = (from.cx() - s.0 / 2.0).clamp(MARGIN, (ctx.w - s.0 - MARGIN).max(MARGIN));
    let bottom = ctx.h - MARGIN - bar::PILL_H;
    let y = if st.cfg.bar.edge == Edge::Bottom && !(st.notch_on(ctx.monitor) && from.cy() < ctx.h / 2.) {
        from.y.min(bottom + 3.0) - gap - s.1
    } else {
        from.bottom().max(MARGIN + bar::PILL_H - 3.0) + gap
    };
    rect(x, y.clamp(MARGIN, (ctx.h - s.1 - MARGIN).max(MARGIN)), s.0, s.1)
}
/// A menu at a point: beside the pointer, or next to the bar, never off the screen.
pub fn at(st: &State, ctx: Ctx, x: f32, y: f32, s: (f32, f32)) -> Rect {
    let bottom = st.cfg.bar.edge == Edge::Bottom;
    if if bottom { y > ctx.h - STRIP } else { y < STRIP } {
        return above(st, ctx, rect(x, if bottom { ctx.h - STRIP } else { STRIP }, 0.0, 0.0), s, 4.0);
    }
    let top = if y + s.1 > ctx.h - MARGIN { y - s.1 } else { y };
    rect(x.clamp(MARGIN, (ctx.w - s.0 - MARGIN).max(MARGIN)), top.clamp(MARGIN, (ctx.h - s.1 - MARGIN).max(MARGIN)), s.0, s.1)
}
pub fn middle(ctx: Ctx, s: (f32, f32)) -> Rect {
    rect(((ctx.w - s.0) / 2.0).round(), ((ctx.h - s.1) / 2.0 - 12.0).max(MARGIN).round(), s.0, s.1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_compose::Gfx;
    fn screen(w: f32, h: f32) -> (Ctx, State) {
        let look = smooth_platform::util::SystemLook { dark: true, transparency: true, animations: true, h24: true, language: "en", accent: None };
        (Ctx { apps: 0, monitor: 0, w, h }, State::new(Default::default(), look))
    }
    fn shared() -> Shared {
        Gfx::fonts().unwrap()
    }
    #[test]
    fn notch_stays_centered_and_never_reserves_a_bottom_slot() {
        let sh = shared();
        for edge in [Edge::Top, Edge::Bottom] {
            for free in [true, false] {
                let (mut ctx, mut st) = screen(1440., 900.);
                st.cfg.bar.notch = true;
                st.cfg.bar.edge = edge;
                st.cfg.bar.free_layout = free;
                st.cfg.bar.order = vec![Island::Pill, Island::Apps, Island::Status];
                let find = |row: &[(Island, Rect)], id| row.iter().find(|p| p.0 == id).unwrap().1;
                let before = islands(&st, &sh, &mut ctx, None);
                let closed = find(&before, Island::Pill);
                assert_eq!((closed.cx(), closed.bottom()), (720., 15.));
                for (width, height) in [(30, 8), (120, 8), (120, 24), (30, 24)] {
                    st.cfg.bar.drop_width = width;
                    st.cfg.bar.drop_height = height;
                    let drop = find(&islands(&st, &sh, &mut ctx, None), Island::Pill);
                    assert_eq!((drop.cx(), drop.bottom()), (720., f32::from(height)));
                    assert_eq!(drop.w, f32::from(width));
                }
                st.notch_open = Some(0);
                assert!(st.notch_closed(1));
                let open = islands(&st, &sh, &mut ctx, None);
                let expanded = find(&open, Island::Pill);
                assert!(expanded.w > closed.w && (expanded.cx() - 720.).abs() <= 0.5 && expanded.y == 0.);
                let panel = islands(&st, &sh, &mut ctx, Some((Island::Pill, (420., 500.))));
                assert_eq!(find(&panel, Island::Pill), rect(510., MARGIN, 420., 500.));
                for row in [before.as_slice(), open.as_slice(), panel.as_slice()] {
                    let app = find(row, Island::Apps);
                    let pill = find(row, Island::Pill);
                    assert!(app.right() <= pill.x || app.x >= pill.right() || app.y >= pill.bottom());
                    if edge == Edge::Bottom {
                        assert_eq!(app, find(&before, Island::Apps));
                    }
                }
            }
        }
    }

    #[test]
    fn app_volume_keeps_the_same_icons_under_the_pointer() {
        use smooth_core::config::Island::*;
        let sh = shared();
        let (mut ctx, mut st) = screen(1920., 1080.);
        st.tasks = (0..20).map(|id| smooth_core::tasks::Task { id: id.to_string(), pinned: true, windows: vec![] }).collect();
        let find = |row: &[(Island, Rect)], k| row.iter().find(|p| p.0 == k).unwrap().1;
        for (free, edge, order) in [
            (false, Edge::Bottom, vec![Cpu, Pill, Apps, Status, ShowDesktop]),
            (false, Edge::Top, vec![Status, Apps, Cpu, Pill, Memory]),
            (true, Edge::Top, vec![Pill, Cpu, Apps, Status]),
            (true, Edge::Bottom, vec![Apps, Status, Pill, Cpu]),
        ] {
            st.cfg.bar.order = order;
            st.cfg.bar.edge = edge;
            st.cfg.bar.free_layout = free;
            for w in [800., 1366., 2560.] {
                ctx.w = w;
                let before = islands(&st, &sh, &mut ctx, None);
                let slots = ctx.apps;
                let panel = Some((Status, (360., 420.)));
                let expanded = islands(&st, &sh, &mut ctx, panel);
                let pill = find(&before, Pill);
                let apps = find(&before, Apps);
                st.app_volume_widths.insert(ctx.monitor, pill.w);
                st.volume_until = Some(std::time::Instant::now() + std::time::Duration::from_secs(30));
                for (name, level) in [("A long program name with many words", Some(0.01)), ("X", Some(1.)), ("Player", None)] {
                    st.app_volume = Some((name.into(), level));
                    let after = islands(&st, &sh, &mut ctx, None);
                    assert_eq!(find(&after, Apps), apps);
                    assert_eq!(ctx.apps, slots);
                    assert_eq!(before.len(), after.len());
                    let shown = find(&after, Pill);
                    if pill.x < apps.x {
                        assert_eq!(shown.right(), pill.right());
                    } else {
                        assert_eq!(shown.x, pill.x);
                    }
                    if w == 2560. && level.is_some() {
                        assert_eq!(shown.w, bar::size(&st, &sh, ctx, Pill).0);
                        assert!(shown.w > pill.w);
                    }
                    assert!(after.iter().all(|(_, r)| r.x >= MARGIN && r.right() <= w - MARGIN), "{after:?}");
                    assert!(after.windows(2).all(|p| p[0].1.right() + GAP <= p[1].1.x), "{after:?}");
                }
                assert_eq!(islands(&st, &sh, &mut ctx, panel), expanded);
                st.volume_until = None;
                assert_eq!(islands(&st, &sh, &mut ctx, None), before);
            }
        }
    }

    #[test]
    fn app_volume_uses_the_actual_side_and_available_gaps_on_each_monitor() {
        use smooth_core::config::Island::*;
        let sh = shared();
        let (mut ctx, mut st) = screen(1600., 900.);
        st.cfg.bar.free_layout = true;
        st.cfg.bar.order = vec![Pill, Apps, Status];
        st.cfg.bar.positions.insert(Pill, 0.9);
        st.cfg.bar.positions.insert(Status, 0.1);
        let before = islands(&st, &sh, &mut ctx, None);
        let old = before.last().unwrap().1;
        assert_eq!(before[2].0, Pill);
        st.app_volume_widths.insert(0, old.w);
        st.app_volume_widths.insert(1, old.w + 40.);
        st.volume_until = Some(std::time::Instant::now() + std::time::Duration::from_secs(30));
        st.app_volume = Some(("Player with a long name".into(), Some(0.9)));
        let after = islands(&st, &sh, &mut ctx, None);
        assert_eq!(before[..2], after[..2]);
        assert_eq!(after[2].1.x, old.x);
        assert_eq!(after[2].1.right(), ctx.w - MARGIN);
        ctx.monitor = 1;
        let other = islands(&st, &sh, &mut ctx, None);
        assert_eq!(other[2].1.x, pos_to_x(0.9, old.w + 40., ctx.w, MARGIN));
        let opened = islands(&st, &sh, &mut ctx, Some((Pill, (460., 440.))));
        assert_eq!(opened.iter().find(|p| p.0 == Pill).unwrap().1.w, 460.);
    }

    #[test]
    fn tray_only_takes_space_for_visible_pins() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1920.0, 1080.0);
        let original = islands(&st, &sh, &mut ctx, None);
        st.cfg.bar.toggle_tray_pin("app:chat:1");
        assert_eq!(islands(&st, &sh, &mut ctx, None), original);
        let mut icon = smooth_platform::tray::Icon::default();
        icon.pin_key = "app:chat:1".into();
        icon.image = Some(smooth_platform::image::Pixels { w: 1, h: 1, bgra: vec![255; 4] }.into());
        st.tray.push(icon);
        let shown = islands(&st, &sh, &mut ctx, None);
        assert!(shown.iter().any(|(i, r)| *i == Island::Tray && r.w > 0.0));
        st.tray[0].hidden = true;
        assert_eq!(islands(&st, &sh, &mut ctx, None), original);
        st.tray[0].hidden = false;
        assert_eq!(islands(&st, &sh, &mut ctx, None), shown);
        for i in 2..=30 {
            let mut other = st.tray[0].clone();
            other.pin_key = format!("app:chat:{i}");
            st.cfg.bar.toggle_tray_pin(&other.pin_key);
            st.tray.push(other);
        }
        let width = bar::size(&st, &sh, ctx, Island::Tray).0;
        assert!(width > 42.0 && width <= ctx.w * 0.2);
    }

    #[test]
    fn neighbours_make_room_for_an_open_panel() {
        let sh = shared();
        for (w, h) in [(1920.0, 1080.0), (2560.0, 1440.0), (1366.0, 768.0), (1080.0, 1920.0)] {
            for grown in [None, Some((Island::Pill, (456.0, 700.0))), Some((Island::Status, (384.0, 500.0)))] {
                let (mut ctx, st) = screen(w, h);
                let v = islands(&st, &sh, &mut ctx, grown);
                assert!(v.iter().any(|i| i.0 == Island::Pill));
                if let Some((i, s)) = grown {
                    let r = v.iter().find(|x| x.0 == i).unwrap().1;
                    assert_eq!((r.w, r.h), s);
                }
                for (i, r) in &v {
                    assert!(r.x >= 0.0 && r.right() <= w && r.y >= 0.0 && r.bottom() <= h, "{i:?} {r:?} on {w}x{h}");
                }
            }
        }
    }
    #[test]
    fn widgets_grow_inward_and_survive_a_narrower_screen() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1920.0, 1080.0);
        st.cfg.bar.order = vec![Island::Pill, Island::Apps, Island::Status, Island::Cpu];
        let cpu = |v: Vec<(Island, Rect)>| v.into_iter().find(|p| p.0 == Island::Cpu).map(|p| p.1);
        let grown = Some((Island::Cpu, (340.0, 420.0)));
        for edge in [Edge::Top, Edge::Bottom] {
            st.cfg.bar.edge = edge;
            let rest = cpu(islands(&st, &sh, &mut ctx, None)).unwrap();
            let open = cpu(islands(&st, &sh, &mut ctx, grown)).unwrap();
            assert_eq!((open.w, open.h), (340.0, 420.0));
            match edge {
                Edge::Top => assert_eq!(open.y, rest.y),
                Edge::Bottom => assert_eq!(open.bottom(), rest.bottom()),
            }
        }
        ctx.w = 380.0;
        assert!(cpu(islands(&st, &sh, &mut ctx, None)).is_none());
        assert!(cpu(islands(&st, &sh, &mut ctx, grown)).is_some());
    }
    #[test]
    fn popovers_clear_the_bar_on_both_edges() {
        let sh = shared();
        for (w, h) in [(1920.0, 1080.0), (1366.0, 768.0), (800.0, 600.0), (540.0, 960.0)] {
            let (mut ctx, mut st) = screen(w, h);
            for edge in [Edge::Bottom, Edge::Top] {
                st.cfg.bar.edge = edge;
                let row = islands(&st, &sh, &mut ctx, None);
                for (_, from) in &row {
                    for size in [(640.0, 740.0), (800.0, 478.0), (384.0, 500.0)] {
                        let r = popover(&st, ctx, *from, size);
                        assert!(r.x >= MARGIN && r.right() <= w - MARGIN && r.y >= MARGIN && r.bottom() <= h - MARGIN, "{r:?} on {w}x{h}");
                        for (_, island) in &row {
                            match edge {
                                Edge::Bottom => assert!(r.bottom() + 10.0 <= island.y),
                                Edge::Top => assert!(r.y >= island.bottom() + 10.0),
                            }
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn start_and_search_replace_the_apps_at_either_edge() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1920.0, 1080.0);
        let owner = crate::overlay::grows_from(&st, &crate::state::What::Start).unwrap();
        assert_eq!(owner, Island::Apps);
        for edge in [Edge::Top, Edge::Bottom] {
            st.cfg.bar.edge = edge;
            let rest = islands(&st, &sh, &mut ctx, None);
            let pill = rest.iter().find(|p| p.0 == Island::Pill).unwrap().1;
            for size in [(640.0, 615.0), (800.0, 478.0)] {
                let open = islands(&st, &sh, &mut ctx, Some((owner, size)));
                let panel = open.iter().find(|p| p.0 == owner).unwrap().1;
                assert_eq!((panel.w, panel.h), size);
                let home = open.iter().find(|p| p.0 == Island::Pill).unwrap().1;
                assert_eq!((home.w, home.h), (pill.w, pill.h));
                assert!(open.windows(2).all(|pair| pair[0].1.right() <= pair[1].1.x));
            }
        }
    }
    #[test]
    fn start_and_search_share_an_anchor() {
        let (ctx, mut st) = screen(1920.0, 1080.0);
        st.cfg.bar.magnify = false;
        let button = rect(902.0, 1033.0, 36.0, 32.0);
        for size in [(640.0, 615.0), (800.0, 478.0)] {
            let r = popover(&st, ctx, button, size);
            assert_eq!((r.w, r.h), size);
            assert_eq!(r.cx(), button.cx());
            assert_eq!(r.bottom(), ctx.h - MARGIN - bar::PILL_H - 10.0);
        }
    }
    #[test]
    fn the_button_for_the_desktop_goes_to_the_corner() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1536.4, 864.0);
        let before = islands(&st, &sh, &mut ctx, None);
        st.cfg.bar.order.push(Island::ShowDesktop);
        let mut after = islands(&st, &sh, &mut ctx, None);
        let (i, r) = after.pop().unwrap();
        assert_eq!((i, r.w, r.h), (Island::ShowDesktop, bar::H, bar::H));
        assert!((ctx.w - MARGIN - 1.0..=ctx.w - MARGIN).contains(&r.right()));
        assert_eq!(after, before, "the others do not make room for it");
        // It gives way to a panel that needs its place.
        for (w, stays) in [(300.0, true), (1500.0, false)] {
            let v = islands(&st, &sh, &mut ctx, Some((Island::Pill, (w, 500.0))));
            assert_eq!(v.iter().any(|(i, _)| *i == Island::ShowDesktop), stays);
        }
        // Anywhere else, and without room to stand apart, it is one of the row.
        st.cfg.bar.order.rotate_right(1);
        let v = islands(&st, &sh, &mut ctx, None);
        assert_eq!((v[0].0, v[0].1.right() + GAP), (Island::ShowDesktop, v[1].1.x));
        st.cfg.bar.order.rotate_left(1);
        let w = before.last().unwrap().1.right() - before[0].1.x + 2.0 * MARGIN + GAP + bar::H;
        let v = islands(&st, &sh, &mut screen(w, 864.0).0, None);
        assert_eq!(v[v.len() - 2].1.right() + GAP, v[v.len() - 1].1.x);
    }
    #[test]
    fn a_full_bar_gives_up_widgets_before_apps() {
        let sh = shared();
        let mut st = screen(0.0, 0.0).1;
        // One that may stand apart from the row has a test of its own.
        st.cfg.bar.order = Island::ALL.iter().copied().filter(|i| *i != Island::ShowDesktop).collect();
        for w in [1920.0, 1366.0, 1080.0, 800.0] {
            let mut ctx = screen(w, 900.0).0;
            let v = islands(&st, &sh, &mut ctx, None);
            for must in [Island::Pill, Island::Status, Island::Apps] {
                assert!(v.iter().any(|i| i.0 == must), "{must:?} on {w}");
            }
            let (first, last) = (v[0].1, v[v.len() - 1].1);
            assert!(first.x >= MARGIN && (first.x - (w - last.right())).abs() <= 1.0, "{first:?} {last:?} on {w}");
        }
    }
    #[test]
    fn task_view_takes_one_slot_and_system_menu_fits_small_screens() {
        use crate::state::{Menu, What};
        let sh = shared();
        let (mut ctx, mut st) = screen(800.0, 600.0);
        let width = bar::size(&st, &sh, ctx, Island::Apps).0;
        st.cfg.bar.task_view = false;
        assert_eq!(width - bar::size(&st, &sh, ctx, Island::Apps).0, bar::SLOT);
        st.cfg.bar.task_view = true;
        for edge in [Edge::Top, Edge::Bottom] {
            st.cfg.bar.edge = edge;
            let apps = islands(&st, &sh, &mut ctx, None).into_iter().find(|i| i.0 == Island::Apps).unwrap().1;
            let size = crate::views::size(&st, &sh, ctx, &What::Menu(Menu::System));
            let menu = at(&st, ctx, apps.x + bar::SLOT / 2.0, apps.cy(), size);
            assert!(menu.x >= MARGIN && menu.right() <= ctx.w - MARGIN && menu.y >= MARGIN && menu.bottom() <= ctx.h - MARGIN);
            assert!(menu.y >= apps.bottom() || menu.bottom() <= apps.y);
        }
    }
    #[test]
    fn free_layout_keeps_apps_centered_and_preserves_custom_gaps() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1920.0, 1080.0);
        st.cfg.bar.free_layout = true;
        st.cfg.bar.positions.insert(Island::Cpu, 0.0);
        st.cfg.bar.positions.insert(Island::Ai, 1.0);
        let v = islands(&st, &sh, &mut ctx, None);
        let find = |k: Island| v.iter().find(|(i, _)| *i == k).unwrap().1;
        let apps = find(Island::Apps);
        assert!((apps.cx() - ctx.w / 2.0).abs() <= 1.0, "apps not centered: {apps:?}");
        let cpu = find(Island::Cpu);
        let ai = find(Island::Ai);
        assert_eq!(cpu.x, MARGIN);
        assert_eq!(ai.right(), ctx.w - MARGIN);
    }
    #[test]
    fn manual_layout_hides_offline_printers_but_keeps_open_panels() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1920.0, 1080.0);
        st.cfg.bar.free_layout = true;
        st.cfg.bar.order = vec![Island::Pill, Island::Apps, Island::Status, Island::Printers];
        let row = islands(&st, &sh, &mut ctx, None);
        assert!(row.iter().all(|(i, _)| *i != Island::Printers));
        let apps = row.iter().find(|(i, _)| *i == Island::Apps).unwrap().1;
        assert!(apps.w >= app_padding(&st));
        ctx.w = 540.0;
        let row = islands(&st, &sh, &mut ctx, Some((Island::Printers, (340.0, 420.0))));
        assert!(row.iter().any(|(i, r)| *i == Island::Printers && r.w == 340.0));
    }
    #[test]
    fn free_layout_resolves_collisions_without_moving_apps() {
        let sh = shared();
        let (mut ctx, mut st) = screen(1920.0, 1080.0);
        st.cfg.bar.free_layout = true;
        st.cfg.bar.positions.insert(Island::Cpu, 0.49);
        st.cfg.bar.positions.insert(Island::Ai, 0.51);
        let v = islands(&st, &sh, &mut ctx, None);
        let apps = v.iter().find(|(i, _)| *i == Island::Apps).unwrap().1;
        assert!((apps.cx() - ctx.w / 2.0).abs() <= 1.0, "apps moved: {apps:?}");
        for pair in v.windows(2) {
            assert!(pair[0].1.right() + GAP <= pair[1].1.x + 0.5, "overlap: {:?} and {:?}", pair[0], pair[1]);
        }
    }
    #[test]
    fn free_layout_grows_panels_within_screen_bounds() {
        let sh = shared();
        for (w, h) in [(1920.0, 1080.0), (1366.0, 768.0)] {
            for grown in [Some((Island::Pill, (456.0, 700.0))), Some((Island::Status, (384.0, 500.0)))] {
                let (mut ctx, mut st) = screen(w, h);
                st.cfg.bar.free_layout = true;
                let v = islands(&st, &sh, &mut ctx, grown);
                for (i, r) in &v {
                    assert!(r.x >= 0.0 && r.right() <= w && r.y >= 0.0 && r.bottom() <= h, "{i:?} {r:?} on {w}x{h}");
                }
                for pair in v.windows(2) {
                    assert!(pair[0].1.right() + GAP <= pair[1].1.x + 0.5, "overlap: {:?} and {:?}", pair[0], pair[1]);
                }
            }
        }
    }
    #[test]
    fn panels_and_menus_stay_on_the_screen() {
        let (ctx, st) = screen(1366.0, 768.0);
        for x in [0.0, 700.0, 1366.0] {
            let r = above(&st, ctx, rect(x, 720.0, 40.0, 40.0), (400.0, 600.0), 10.0);
            assert!(r.x >= MARGIN && r.right() <= ctx.w - MARGIN && r.y >= MARGIN && r.bottom() < 720.0);
            let r = at(&st, ctx, x, 767.0, (200.0, 300.0));
            assert!(r.x >= MARGIN && r.right() <= ctx.w - MARGIN && r.bottom() <= ctx.h);
        }
    }
}
