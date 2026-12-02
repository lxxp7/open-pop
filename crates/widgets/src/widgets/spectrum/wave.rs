use tiny_skia::Pixmap;

use super::{canon_dims, premul, wave_proj, Orient, Spectrum};
use crate::render::mix;

impl Spectrum {
    fn ensure_wave_lut(&mut self, lh: usize, fill_a: f32) {
        let c = self.base.c1();
        let key = lh as u64
            ^ ((fill_a * 65536.0) as u64) << 20
            ^ ((c[0] * 255.0) as u64) << 40
            ^ ((c[1] * 255.0) as u64) << 48
            ^ ((c[2] * 255.0) as u64) << 56;
        if key == self.wave_lut_key && self.wave_lut.len() == lh {
            return;
        }
        self.wave_lut_key = key;
        let top = (fill_a * 1.5).min(1.0);
        let lhf = lh as f32;
        self.wave_lut = (0..lh)
            .map(|y| {
                let t = ((lhf - (y as f32 + 0.5)) / (lhf * 0.9)).clamp(0.0, 1.0);
                premul(c, (top * t * 255.0 + 0.5) as u32)
            })
            .collect();
    }

    pub(super) fn draw_wave(
        &mut self,
        pm: &mut Pixmap,
        w: u32,
        h: u32,
        orient: Orient,
        levels: &[f32],
    ) {
        let n = levels.len();
        if n < 2 {
            return;
        }
        let (lwf, lhf) = canon_dims(orient, w, h);
        let (a, b) = (self.base.c1(), self.base.c2());
        let alpha = self.base.alpha();
        self.wave_pts.clear();
        self.wave_pts.extend(
            levels
                .iter()
                .enumerate()
                .map(|(i, &lv)| (i as f32 * lwf / (n - 1) as f32, lhf - 4.0 - lv * lhf * 0.9)),
        );

        let fill_a = self.base.cfg.f32("wave_fill_opacity", 0.12) * alpha;
        if fill_a > 0.005 {
            self.ensure_wave_lut(lhf as usize, fill_a);
            crate::widgets::wave::sample_curve(&self.wave_pts, &mut self.wave_poly);
            let proj = wave_proj(orient, w, h);
            crate::widgets::wave::fill_under(
                pm.data_mut(),
                proj,
                &self.wave_poly,
                lwf as usize,
                lhf as usize,
                &self.wave_lut,
            );
        }

        let a255 = (alpha * 255.0 + 0.5) as u32;
        let lw = lwf as usize;
        self.wave_cols.clear();
        self.wave_cols
            .extend((0..lw).map(|m| premul(mix(a, b, (m as f32 + 0.5) / lwf), a255)));
        if fill_a <= 0.005 {
            crate::widgets::wave::sample_curve(&self.wave_pts, &mut self.wave_poly);
        }
        let r = (self.base.cfg.f32("wave_line_width", 2.0) * 0.5).max(0.25);
        crate::widgets::wave::stroke_polyline(
            pm.data_mut(),
            wave_proj(orient, w, h),
            &self.wave_poly,
            lw,
            lhf as usize,
            r,
            &self.wave_cols,
            &mut self.wave_stroke,
        );
    }
}
