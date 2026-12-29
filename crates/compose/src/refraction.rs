//! Wallpaper coordinates stay fixed in the centre and bend inward along the rounded bevel.
use crate::{Bitmap, Shape};
use smooth_shapes::Rect;
use std::rc::Rc;

pub(crate) fn offset(x: f32, y: f32, hw: f32, hh: f32, r: f32) -> (f32, f32) {
    let dx = (x.abs() - hw + r).max(0.);
    let dy = (y.abs() - hh + r).max(0.);
    let len = (dx * dx + dy * dy).sqrt();
    let bend = if len > 0. && r > 0. { r * (1. - (1. - len / r).max(0.).sqrt()).powi(2) / len } else { 0. };
    (-x.signum() * dx * bend, -y.signum() * dy * bend)
}

pub fn refract(wall: &Bitmap, screen: Rect, shape: Shape) -> Rc<Bitmap> {
    let a = shape.rect;
    let (hw, hh) = (a.w * 0.5, a.h * 0.5);
    let r = shape.radius.min(hw).min(hh);
    let (w, h) = (hw.ceil().max(1.) as u32, hh.ceil().max(1.) as u32);
    let mut pixels = Vec::with_capacity((w * h * 4) as usize);
    let scale = (wall.w as f32 / screen.w).min(wall.h as f32 / screen.h);
    let ox = (a.cx() - screen.cx()) * scale + (wall.w - 1) as f32 * 0.5;
    let oy = (a.cy() - screen.cy()) * scale + (wall.h - 1) as f32 * 0.5;
    let src = wall.bgra.as_chunks::<4>().0;
    for row in 0..h {
        let y = (row as f32 + 0.5) * a.h / h as f32 - hh;
        for col in 0..w {
            let x = (col as f32 + 0.5) * a.w / w as f32 - hw;
            let (dx, dy) = offset(x, y, hw, hh, r);
            let u = (ox + (x + dx) * scale).clamp(0., (wall.w - 1) as f32);
            let v = (oy + (y + dy) * scale).clamp(0., (wall.h - 1) as f32);
            // Interpolate subpixel positions while dragging across the desktop.
            let (i, j) = (u as u32, v as u32);
            let next = (i + 1).min(wall.w - 1);
            let line = |row: u32| {
                let base = row * wall.w;
                (src[(base + i) as usize], src[(base + next) as usize])
            };
            let ((tl, tr), (bl, br)) = (line(j), line((j + 1).min(wall.h - 1)));
            let (fx, fy) = (((u - i as f32) * 256.) as u32, ((v - j as f32) * 256.) as u32);
            for c in 0..4 {
                let mix = |l: u8, r: u8| l as u32 * (256 - fx) + r as u32 * fx;
                pixels.push(((mix(tl[c], tr[c]) * (256 - fy) + mix(bl[c], br[c]) * fy + 32768) >> 16) as u8);
            }
        }
    }
    Bitmap::new(w, h, pixels)
}

#[cfg(test)]
mod tests {
    use super::*;
    use smooth_shapes::rect;

    #[test]
    fn bends_both_edges_but_tracks_the_desktop_in_the_middle() {
        let wall = Bitmap::new(100, 50, (0..5000).flat_map(|i| [(i % 100) as u8, (i / 100) as u8, 0, 255]).collect());
        let lens = |x| refract(&wall, rect(0., 0., 200., 100.), Shape { rect: rect(x, 0., 100., 100.), radius: 24. });
        let image = lens(50.);
        let at = |i: usize| image.bgra[(25 * 50 + i) * 4usize];
        assert!(at(0) > 30 && at(49) < 69);
        assert_eq!(at(0) + at(49), 99);
        assert_eq!(at(25), 50);
        assert_eq!(lens(-100.).bgra[0], 0);
        assert_eq!(lens(200.).bgra[0], 99);
    }
}
