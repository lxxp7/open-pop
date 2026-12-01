//! Shared `tiny-skia` drawing primitives for all widgets.

use tiny_skia::{
    Color, FillRule, GradientStop, LinearGradient, Paint, Path, PathBuilder, Pixmap, Point, Rect,
    Shader, SpreadMode, Stroke, Transform,
};

use crate::theme::{hex_rgb, Rgb, Style};

const KAPPA: f32 = 0.552_284_8;

pub fn sk(rgb: Rgb, alpha: f32) -> Color {
    Color::from_rgba(
        rgb[0].clamp(0.0, 1.0),
        rgb[1].clamp(0.0, 1.0),
        rgb[2].clamp(0.0, 1.0),
        alpha.clamp(0.0, 1.0),
    )
    .unwrap_or(Color::TRANSPARENT)
}

pub fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    [
        a[0] + (b[0] - a[0]) * t,
        a[1] + (b[1] - a[1]) * t,
        a[2] + (b[2] - a[2]) * t,
    ]
}

pub fn round_rect_path(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let r = r.max(0.0).min(w / 2.0).min(h / 2.0);
    let mut pb = PathBuilder::new();
    if r <= 0.01 {
        pb.push_rect(Rect::from_xywh(x, y, w, h)?);
        return pb.finish();
    }
    let k = KAPPA * r;
    let (x0, y0, x1, y1) = (x, y, x + w, y + h);
    pb.move_to(x0 + r, y0);
    pb.line_to(x1 - r, y0);
    pb.cubic_to(x1 - r + k, y0, x1, y0 + r - k, x1, y0 + r);
    pb.line_to(x1, y1 - r);
    pb.cubic_to(x1, y1 - r + k, x1 - r + k, y1, x1 - r, y1);
    pb.line_to(x0 + r, y1);
    pb.cubic_to(x0 + r - k, y1, x0, y1 - r + k, x0, y1 - r);
    pb.line_to(x0, y0 + r);
    pb.cubic_to(x0, y0 + r - k, x0 + r - k, y0, x0 + r, y0);
    pb.close();
    pb.finish()
}

pub fn fill_rect_fast(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, color: Color) {
    let Some(rect) = Rect::from_xywh(x, y, w.max(0.01), h.max(0.01)) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = false;
    pm.fill_rect(rect, &paint, Transform::identity(), None);
}

pub fn fill_round_rect(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, r: f32, color: Color) {
    let Some(path) = round_rect_path(x, y, w, h, r) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    pm.fill_path(
        &path,
        &paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
}

pub fn vgrad(bottom_y: f32, top_y: f32, bottom: Color, top: Color) -> Shader<'static> {
    LinearGradient::new(
        Point::from_xy(0.0, bottom_y),
        Point::from_xy(0.0, top_y),
        vec![GradientStop::new(0.0, bottom), GradientStop::new(1.0, top)],
        SpreadMode::Pad,
        Transform::identity(),
    )
    .unwrap_or(Shader::SolidColor(top))
}

#[allow(clippy::too_many_arguments)]
pub fn stroke_round_rect(
    pm: &mut Pixmap,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    color: Color,
    width: f32,
) {
    let Some(path) = round_rect_path(x, y, w, h, r) else {
        return;
    };
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    let stroke = Stroke {
        width,
        ..Stroke::default()
    };
    pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
}

pub fn draw_scrim(pm: &mut Pixmap, style: &Style, x: f32, y: f32, w: f32, h: f32) {
    if !style.get_bool("scrim_enabled", true) {
        return;
    }
    let a = style.get_f32("scrim_opacity", 0.68);
    if a <= 0.0 {
        return;
    }
    let col = hex_rgb(style.get("scrim_color"), [0.04, 0.05, 0.08]);
    let r = style.get_f32("scrim_radius", 20.0) * style.scale();

    for (grow, frac) in [(16.0_f32, 0.26_f32), (8.0, 0.36), (0.0, 0.38)] {
        fill_round_rect(
            pm,
            x - grow,
            y - grow,
            w + 2.0 * grow,
            h + 2.0 * grow,
            r + grow,
            sk(col, a * frac),
        );
    }
    stroke_round_rect(
        pm,
        x + 0.5,
        y + 0.5,
        w - 1.0,
        h - 1.0,
        r,
        sk([1.0, 1.0, 1.0], 0.06 * (a / 0.68).min(1.0)),
        1.0,
    );
}

pub fn scrim_around(pm: &mut Pixmap, style: &Style, x: f32, y: f32, w: f32, h: f32) {
    let p = style.pad();
    draw_scrim(pm, style, x - p, y - p, w + 2.0 * p, h + 2.0 * p);
}

#[allow(clippy::too_many_arguments)]
pub fn stroke_arc(
    pm: &mut Pixmap,
    cx: f32,
    cy: f32,
    radius: f32,
    start: f32,
    end: f32,
    width: f32,
    color: Color,
    round_cap: bool,
) {
    if (end - start).abs() < 1e-3 || radius <= 0.0 {
        return;
    }
    let steps = ((end - start).abs() / 0.12).ceil().max(2.0) as usize;
    let mut pb = PathBuilder::new();
    for i in 0..=steps {
        let t = start + (end - start) * (i as f32 / steps as f32);
        let (px, py) = (cx + t.cos() * radius, cy + t.sin() * radius);
        if i == 0 {
            pb.move_to(px, py);
        } else {
            pb.line_to(px, py);
        }
    }
    let Some(path) = pb.finish() else { return };
    let mut paint = Paint::default();
    paint.set_color(color);
    paint.anti_alias = true;
    let stroke = Stroke {
        width,
        line_cap: if round_cap {
            tiny_skia::LineCap::Round
        } else {
            tiny_skia::LineCap::Butt
        },
        ..Stroke::default()
    };
    pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
}

pub fn stroke_circle(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, color: Color, width: f32) {
    if let Some(path) = PathBuilder::from_circle(cx, cy, r) {
        let mut paint = Paint::default();
        paint.set_color(color);
        paint.anti_alias = true;
        let stroke = Stroke {
            width,
            ..Stroke::default()
        };
        pm.stroke_path(&path, &paint, &stroke, Transform::identity(), None);
    }
}
