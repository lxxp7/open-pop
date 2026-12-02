use tiny_skia::Pixmap;

use super::{
    apply_edge_fade_region, bar_px, canon_dims, canon_rect, clear_region, corner_radius, emit_span,
    orient_transform, premul, Orient, Spectrum,
};
use crate::render::{fill_rect_fast, fill_round_rect, sk};
use crate::widgets::Damage;

impl Spectrum {
    #[allow(clippy::needless_range_loop)]
    pub(super) fn draw_bars_incremental(
        &mut self,
        pm: &mut Pixmap,
        w: u32,
        h: u32,
        orient: Orient,
        levels: &[f32],
    ) -> Damage {
        let n = levels.len();
        let (main_len, cross_len) = if orient.vertical() {
            (w as f32, h as f32)
        } else {
            (h as f32, w as f32)
        };
        let (slot, bw, span) = self.geom(main_len, cross_len, n);
        let span_px = span.max(1.0) as usize;
        self.ensure_lut(span_px);

        let floor = self.base.cfg.f32("floor_level", 0.04);
        let radius_mode = self.base.cfg.str("bar_radius", "top");
        let glow_a = if self.base.cfg.str("glow_mode", "soft") == "none" {
            0.0
        } else {
            self.base.cfg.f32("glow_opacity", 0.40) * self.base.alpha()
        };
        let glow_g = if self.base.cfg.str("glow_mode", "soft") == "wide" {
            16.0
        } else {
            9.0
        } * self.base.scale();

        let cur: Vec<i32> = levels.iter().map(|&lv| bar_px(lv, floor, span)).collect();

        let full = self.last_dims != (w, h) || self.prev_px.len() != n;
        self.last_dims = (w, h);

        let (lo, hi) = if full {
            (0usize, n.saturating_sub(1))
        } else {
            let mut lo = n;
            let mut hi = 0usize;
            for (i, (&a, &b)) in cur.iter().zip(&self.prev_px).enumerate() {
                if a != b {
                    lo = lo.min(i);
                    hi = hi.max(i);
                }
            }
            if lo > hi {
                self.prev_px = cur;
                return Some((0, 0, 0, 0));
            }
            let spill = ((glow_g + 3.0) / slot).ceil() as usize + 1;
            (lo.saturating_sub(spill), (hi + spill).min(n - 1))
        };

        let m0 = (lo as f32 * slot).floor().max(0.0) as u32;
        let m1 = (((hi + 1) as f32 * slot).ceil() as u32).min(main_len as u32);
        let (rx, ry, rw, rh) = if orient.vertical() {
            (m0, 0, m1.saturating_sub(m0), h)
        } else {
            (0, m0, w, m1.saturating_sub(m0))
        };
        clear_region(pm, w, rx, ry, rw, rh);
        let clip = (rx as i32, ry as i32, (rx + rw) as i32, (ry + rh) as i32);

        // halo (under the bars): only the visible fringe is painted: the side
        // "wings" along the bar height plus a solid cap above. The centre would
        // be covered by the opaque bar anyway, so skip the double write.
        if glow_a > 0.01 {
            let gpx = premul(self.base.c1(), (glow_a.clamp(0.0, 1.0) * 255.0) as u32);
            let g = glow_g.ceil() as i32;
            let data = pm.data_mut();
            let (wi, hi2) = (w as i32, h as i32);
            for i in lo..=hi {
                let bh = cur[i];
                if bh <= 0 {
                    continue;
                }
                let bx0 = (i as f32 * slot + (slot - bw) / 2.0).round() as i32;
                let bx1 = bx0 + bw.round() as i32;
                let cap =
                    corner_radius(&radius_mode, bw, bh as f32, self.base.scale()).ceil() as i32;
                for cross in 0..bh + g {
                    if cross < bh - cap {
                        emit_span(data, wi, hi2, orient, bx0 - g, bx0, cross, clip, gpx, true);
                        emit_span(data, wi, hi2, orient, bx1, bx1 + g, cross, clip, gpx, true);
                    } else {
                        emit_span(
                            data,
                            wi,
                            hi2,
                            orient,
                            bx0 - g,
                            bx1 + g,
                            cross,
                            clip,
                            gpx,
                            true,
                        );
                    }
                }
            }
        }

        for i in lo..=hi {
            let px = cur[i];
            if px <= 0 {
                continue;
            }
            let x0 = i as f32 * slot + (slot - bw) / 2.0;
            let r = corner_radius(&radius_mode, bw, px as f32, self.base.scale());
            let paint = self.bar_paint(i, n, span_px);
            let sampler = |d: i32| paint.at(d);
            self.blit_bar_rounded(pm, w, h, orient, x0, bw, px, r, 0, sampler, clip);
        }

        self.prev_px = cur;

        let fade = self.base.cfg.f32("edge_fade", 0.10).clamp(0.0, 0.49);
        if fade > 0.005 {
            apply_edge_fade_region(pm, w, h, orient, fade, rx, ry, rw, rh);
        }

        if full {
            None
        } else {
            Some((rx, ry, rw.max(1), rh.max(1)))
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn blit_bar_rounded(
        &self,
        pm: &mut Pixmap,
        w: u32,
        h: u32,
        orient: Orient,
        main0: f32,
        main_w: f32,
        px: i32,
        r: f32,
        base_off: i32,
        sampler: impl Fn(i32) -> [u8; 4],
        clip: (i32, i32, i32, i32),
    ) {
        let data = pm.data_mut();
        let (wi, hi) = (w as i32, h as i32);
        let m0 = main0.round() as i32;
        let m1 = (main0 + main_w).round() as i32;
        let r = r.max(0.0);
        for cross in 0..px {
            let inset = if r > 0.5 {
                let dtop = (px - 1 - cross) as f32;
                if dtop < r {
                    (r - (r * r - (r - dtop) * (r - dtop)).max(0.0).sqrt()).round() as i32
                } else {
                    0
                }
            } else {
                0
            };
            let col = sampler(cross);
            let opaque = col[3] == 255;
            emit_span(
                data,
                wi,
                hi,
                orient,
                m0 + inset,
                m1 - inset,
                cross + base_off,
                clip,
                col,
                opaque,
            );
        }
    }

    pub(super) fn draw_bars_full(
        &mut self,
        pm: &mut Pixmap,
        w: u32,
        h: u32,
        orient: Orient,
        levels: &[f32],
    ) {
        let (wf, hf) = (w as f32, h as f32);
        let n = levels.len();
        let (main_len, cross_len) = canon_dims(orient, w, h);
        let (slot, bw, mut span) = self.geom(main_len, cross_len, n);
        let mirror = self.base.cfg.bool("mirror", false);
        let base_off = if mirror { (cross_len * 0.5) as i32 } else { 0 };
        if mirror {
            span = cross_len * 0.46;
        }
        let floor = self.base.cfg.f32("floor_level", 0.04);
        self.ensure_lut(span.max(1.0) as usize);
        let span_px = span.max(1.0) as usize;
        let radius_mode = self.base.cfg.str("bar_radius", "top");
        let alpha = self.base.alpha();

        let glow_mode = self.base.cfg.str("glow_mode", "soft");
        if glow_mode != "none" {
            let ga = self.base.cfg.f32("glow_opacity", 0.40) * alpha;
            let g = if glow_mode == "wide" { 16.0 } else { 9.0 } * self.base.scale();
            for (i, &lv) in levels.iter().enumerate() {
                if lv < floor {
                    continue;
                }
                let bh = (lv * span).max(2.0);
                let x0 = i as f32 * slot + (slot - bw) / 2.0;
                let (gx, gy, gw, gh) = canon_rect(
                    orient,
                    wf,
                    hf,
                    x0 - g,
                    bw + 2.0 * g,
                    base_off as f32 - g,
                    bh + 2.0 * g,
                );
                fill_rect_fast(pm, gx, gy, gw, gh, sk(self.base.c1(), ga));
            }
        }

        for (i, &lv) in levels.iter().enumerate() {
            if lv < floor {
                continue;
            }
            let px = (lv * span).max(2.0).round() as i32;
            let x0 = i as f32 * slot + (slot - bw) / 2.0;
            let r = corner_radius(&radius_mode, bw, px as f32, self.base.scale());
            let paint = self.bar_paint(i, n, span_px);
            self.blit_bar_rounded(
                pm,
                w,
                h,
                orient,
                x0,
                bw,
                px,
                r,
                base_off,
                |d| paint.at(d),
                (0, 0, w as i32, h as i32),
            );
            if mirror {
                let ma = (self.base.cfg.f32("mirror_opacity", 0.35) * alpha * 255.0) as u32;
                let col = premul(self.band_color(i, n), ma);
                self.blit_reflection(pm, w, h, orient, x0, bw, px, r, base_off, col);
            }
        }

        let peak_mode = self.base.cfg.str("peak_mode", "none");
        let pa = self.base.cfg.f32("peak_opacity", 0.40) * alpha;
        if peak_mode == "ledge" && self.peaks.len() == n {
            let min_gap = self.base.cfg.f32("peak_min_gap", 0.06);
            for (i, &lv) in levels.iter().enumerate() {
                let pk = self.peaks[i];
                if lv < floor || (pk - lv) < min_gap {
                    continue;
                }
                let bh = (pk * span).max(2.0);
                let x0 = i as f32 * slot + (slot - bw) / 2.0;
                let (rx, ry, rw2, _rh) =
                    canon_rect(orient, wf, hf, x0, bw, base_off as f32 + bh, 2.5);
                fill_round_rect(pm, rx, ry, rw2, 2.5, 1.25, sk(self.band_color(i, n), pa));
            }
        } else if peak_mode == "line" && self.peaks.len() == n {
            let xf = orient_transform(orient, w, h);
            let mut pb = tiny_skia::PathBuilder::new();
            let mut count = 0;
            for (i, &lv) in levels.iter().enumerate() {
                if lv < floor {
                    continue;
                }
                let x = i as f32 * slot + slot / 2.0;
                let y = cross_len - (base_off as f32 + (self.peaks[i] * span).max(2.0));
                if count == 0 {
                    pb.move_to(x, y);
                } else {
                    pb.line_to(x, y);
                }
                count += 1;
            }
            if count > 1 {
                if let Some(path) = pb.finish() {
                    let mut paint = tiny_skia::Paint::default();
                    paint.set_color(sk(self.base.c2(), pa));
                    paint.anti_alias = true;
                    let stroke = tiny_skia::Stroke {
                        width: 1.5,
                        ..tiny_skia::Stroke::default()
                    };
                    pm.stroke_path(&path, &paint, &stroke, xf, None);
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn blit_reflection(
        &self,
        pm: &mut Pixmap,
        w: u32,
        h: u32,
        orient: Orient,
        main0: f32,
        main_w: f32,
        px: i32,
        r: f32,
        base_off: i32,
        col: [u8; 4],
    ) {
        let data = pm.data_mut();
        let (wi, hi) = (w as i32, h as i32);
        let m0 = main0.round() as i32;
        let m1 = (main0 + main_w).round() as i32;
        let r = r.max(0.0);
        let full = (0, 0, wi, hi);
        for d in 0..px {
            let f = 1.0 - d as f32 / px.max(1) as f32;
            let c = [
                (col[0] as f32 * f) as u8,
                (col[1] as f32 * f) as u8,
                (col[2] as f32 * f) as u8,
                (col[3] as f32 * f) as u8,
            ];
            let inset = if r > 0.5 && (d as f32) < r {
                let dd = d as f32;
                (r - (r * r - (r - dd) * (r - dd)).max(0.0).sqrt()).round() as i32
            } else {
                0
            };
            let cross = base_off - d - 1;
            if cross < 0 {
                break;
            }
            emit_span(
                data,
                wi,
                hi,
                orient,
                m0 + inset,
                m1 - inset,
                cross,
                full,
                c,
                c[3] == 255,
            );
        }
    }
}
