use tiny_skia::{Pixmap, Transform};

use super::Spectrum;
use crate::render::{mix, round_rect_path, sk};

impl Spectrum {
    pub(super) fn draw_ring(&self, pm: &mut Pixmap, w: f32, h: f32, levels: &[f32], energy: f32) {
        let n = levels.len();
        let (a, b) = (self.base.c1(), self.base.c2());
        let (cx, cy) = (w / 2.0, h / 2.0);
        let r0 = w.min(h) * 0.22 * (1.0 + 0.10 * energy);
        let span = w.min(h) * 0.26;
        let gap = self.base.cfg.f32("ring_inner_gap", 3.0) * self.base.scale();
        let axis = self.base.cfg.str("gradient_axis", "amplitude");
        let floor = self.base.cfg.f32("floor_level", 0.04);
        let alpha = self.base.alpha();

        crate::render::stroke_circle(
            pm,
            cx,
            cy,
            r0 - gap - 4.0,
            sk([1.0, 1.0, 1.0], 0.14 * alpha),
            1.5,
        );

        let start = self.base.cfg.f32("ring_start_angle", 270.0).to_radians();
        let sign = if self.base.cfg.str("ring_direction", "cw") == "ccw" {
            -1.0
        } else {
            1.0
        };
        let step = std::f32::consts::TAU / n as f32;
        let bw = (r0 * step * 0.55).max(2.0);

        for (i, &lv) in levels.iter().enumerate() {
            if lv < floor {
                continue;
            }
            let ang = start + sign * i as f32 * step;
            let ln = (lv * span).max(2.0);
            let mut col = if axis == "frequency" || axis == "both" {
                mix(a, b, i as f32 / (n.max(2) - 1) as f32)
            } else {
                a
            };
            if axis == "amplitude" || axis == "both" {
                col = mix(
                    mix(col, [0.0, 0.0, 0.0], 0.25),
                    mix(col, [1.0, 1.0, 1.0], 0.30),
                    lv,
                );
            }
            let (ca, sa) = (ang.cos(), ang.sin());
            let (ox, oy) = (cx + ca * r0, cy + sa * r0);
            let t = Transform::from_row(ca, sa, -sa, ca, ox, oy);
            if let Some(path) = round_rect_path(0.0, -bw / 2.0, ln, bw, bw / 2.0) {
                let mut paint = tiny_skia::Paint::default();
                paint.set_color(sk(col, alpha));
                paint.anti_alias = true;
                pm.fill_path(&path, &paint, tiny_skia::FillRule::Winding, t, None);
            }
        }
    }
}
