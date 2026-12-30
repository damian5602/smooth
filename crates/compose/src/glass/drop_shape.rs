//! The notch and the pill have matching Bézier segments so Windows can morph
//! the clip and its rim together while the size springs run independently.
use super::*;
use windows::Graphics::{IGeometrySource2D, IGeometrySource2D_Impl};
use windows::Win32::Graphics::Direct2D::{Common::*, *};
use windows::Win32::System::WinRT::Graphics::Direct2D::{IGeometrySource2DInterop, IGeometrySource2DInterop_Impl};

#[implement(IGeometrySource2D, IGeometrySource2DInterop)]
struct Source(ID2D1Geometry);
impl IGeometrySource2D_Impl for Source_Impl {}
impl IGeometrySource2DInterop_Impl for Source_Impl {
    fn GetGeometry(&self) -> Result<ID2D1Geometry> {
        Ok(self.0.clone())
    }
    fn TryGetGeometryUsingFactory(&self, factory: Ref<ID2D1Factory>) -> Result<ID2D1Geometry> {
        if factory.as_ref() == Some(&unsafe { self.0.GetFactory()? }) {
            self.GetGeometry()
        } else {
            Err(windows::Win32::Foundation::E_NOTIMPL.into())
        }
    }
}

fn path(gfx: &Gfx, shape: Shape, drop: bool) -> Result<CompositionPath> {
    // Percentages of the current glass bounds. The upper stroke stays above the monitor.
    let (side, bottom, corner, control_x, control_y, lower_x) = if drop {
        (25., 43.75, 50., 17., 22., 33.25)
    } else {
        // Keep the top corners flared, leaving room for the cover and the buttons.
        let inset = (shape.rect.h * 0.12).min(shape.rect.w * 0.06);
        let side = 100. * inset / shape.rect.w;
        let rx = (70. * shape.radius / shape.rect.w).min(50. - side);
        let ry = 70. * shape.radius / shape.rect.h;
        (side, side + rx, ry, side * 0.68, ry * 0.448, side + rx * 0.448)
    };
    let y = -4.;
    let p = |x, y| Vector2 { X: x, Y: y };
    let curve = |point1, point2, point3| D2D1_BEZIER_SEGMENT { point1, point2, point3 };
    unsafe {
        let geometry = gfx.factory.CreatePathGeometry()?;
        let sink = geometry.Open()?;
        sink.BeginFigure(p(0., y), D2D1_FIGURE_BEGIN_FILLED);
        sink.AddBezier(&curve(p(control_x, y), p(side, control_y), p(side, corner)));
        sink.AddLine(p(side, 100. - corner));
        sink.AddBezier(&curve(p(side, 100. - control_y), p(lower_x, 100.), p(bottom, 100.)));
        sink.AddLine(p(100. - bottom, 100.));
        sink.AddBezier(&curve(p(100. - lower_x, 100.), p(100. - side, 100. - control_y), p(100. - side, 100. - corner)));
        sink.AddLine(p(100. - side, corner));
        sink.AddBezier(&curve(p(100. - side, control_y), p(100. - control_x, y), p(100., y)));
        sink.EndFigure(D2D1_FIGURE_END_CLOSED);
        sink.Close()?;
        let source: IGeometrySource2D = Source(geometry.cast()?).into();
        CompositionPath::Create(&source)
    }
}

pub(super) struct Notch {
    original_clip: CompositionClip,
    original_rim: CompositionShape,
    geometry: CompositionPathGeometry,
    pub(super) shadow: SpriteVisual,
    closed: bool,
}

impl Glass {
    pub fn is_drop(&self) -> bool {
        self.notch.borrow().as_ref().is_some_and(|s| s.closed)
    }

    // The usual nine-grid shadow has round corners. Use the same animated path
    // as the clip for the opacity mask, including the flared top corners.
    fn notch_shadow(&self, geo: &CompositionPathGeometry) -> Result<SpriteVisual> {
        let c = &self.gfx.compositor;
        let mask = c.CreateShapeVisual()?;
        let size = Vector2 { X: 400., Y: 100. };
        mask.SetSize(size)?;
        let fill = c.CreateSpriteShapeWithGeometry(geo)?;
        fill.SetScale(Vector2 { X: 4., Y: 1. })?;
        fill.SetFillBrush(&c.CreateColorBrushWithColor(ui_color(Color::WHITE))?)?;
        mask.Shapes()?.Append(&fill)?;
        let surface = c.CreateVisualSurface()?;
        surface.SetSourceVisual(&mask)?;
        surface.SetSourceSize(size)?;
        let brush = c.CreateSurfaceBrushWithSurface(&surface)?;
        brush.SetStretch(CompositionStretch::Fill)?;
        let shadow = c.CreateDropShadow()?;
        shadow.SetMask(&brush)?;
        shadow.SetOpacity(0.42)?;
        shadow.StartAnimation(h!("BlurRadius"), &self.expr(h!("Min(g.h * 0.48, 36)"))?)?;
        shadow.StartAnimation(h!("Offset"), &self.expr(h!("Vector3(0, Min(g.h * 0.09, 7), 0)"))?)?;
        let v = c.CreateSpriteVisual()?;
        v.SetShadow(&shadow)?;
        v.StartAnimation(h!("Offset"), &self.expr(h!("Vector3(g.px - g.w * g.ax, g.py - g.h * g.ay, 0)"))?)?;
        v.StartAnimation(h!("Size"), &self.expr(h!("Vector2(g.w, g.h)"))?)?;
        Ok(v)
    }

    pub fn shape_notch(&self, active: bool, closed: bool, target: Shape, spring: Option<Spring>) -> Result<()> {
        let mut saved = self.notch.borrow_mut();
        if !active && saved.is_none() {
            return Ok(());
        }
        let previous = self.target();
        let c = &self.gfx.compositor;
        if active {
            if let Some(notch) = saved.as_mut() {
                if notch.closed == closed && (closed || previous.rect.w == target.rect.w && previous.rect.h == target.rect.h) {
                    return Ok(());
                }
                let to = path(&self.gfx, target, closed)?;
                notch.geometry.StopAnimation(h!("Path"))?;
                notch.geometry.SetPath(&to)?;
                if let Some(s) = spring.filter(|_| closed != notch.closed) {
                    let morph = c.CreatePathKeyFrameAnimation()?;
                    morph.InsertKeyFrame(0., &path(&self.gfx, previous, notch.closed)?)?;
                    morph.InsertKeyFrameWithEasingFunction(1., &to, &ease(c)?)?;
                    morph.SetDuration(span(s.period().mul_f32(if closed { 3.8 } else { 1.8 })))?;
                    notch.geometry.StartAnimation(h!("Path"), &morph)?;
                }
                notch.closed = closed;
                return Ok(());
            }
        }
        let body = self.tint.Parent()?;
        let shapes = self.rim.Shapes()?;
        let brush = shapes.GetAt(0)?.cast::<CompositionSpriteShape>()?.StrokeBrush()?;
        if let Some(old) = saved.take() {
            body.SetClip(&old.original_clip)?;
            old.original_rim.cast::<CompositionSpriteShape>()?.SetStrokeBrush(&brush)?;
            shapes.SetAt(0, &old.original_rim)?;
            self.root.Children()?.Remove(&old.shadow)?;
            return self.shadow.SetIsVisible(true);
        }
        let geo = c.CreatePathGeometryWithPath(&path(&self.gfx, target, closed)?)?;
        let clip = c.CreateGeometricClipWithGeometry(&geo)?;
        let rim = c.CreateSpriteShapeWithGeometry(&geo)?;
        rim.SetStrokeBrush(&brush)?;
        rim.SetStrokeThickness(1.)?;
        rim.SetIsStrokeNonScaling(true)?;
        let offset = self.expr(h!("Vector2(g.px - g.w * g.ax, g.py - g.h * g.ay)"))?;
        let scale = self.expr(h!("Vector2(g.w / 100, g.h / 100)"))?;
        clip.StartAnimation(h!("Offset"), &offset)?;
        clip.StartAnimation(h!("Scale"), &scale)?;
        rim.StartAnimation(h!("Offset"), &offset)?;
        rim.StartAnimation(h!("Scale"), &scale)?;
        // Older Windows compositors without VisualSurface can still show the notch.
        let shadow = self.notch_shadow(&geo).or_else(|_| c.CreateSpriteVisual())?;
        self.root.Children()?.InsertAtBottom(&shadow)?;
        self.shadow.SetIsVisible(false)?;
        *saved = Some(Notch { original_clip: body.Clip()?, original_rim: shapes.GetAt(0)?, geometry: geo, shadow, closed });
        body.SetClip(&clip)?;
        shapes.SetAt(0, &rim)
    }
}
