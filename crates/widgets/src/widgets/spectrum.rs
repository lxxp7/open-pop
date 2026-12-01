use std::sync::Arc;
use std::time::Instant;

use tiny_skia::{Pixmap, Transform};

use super::{Base, Damage, DrawCtx, Shared, Widget};
use crate::audio::AudioEngine;
use crate::render::{fill_rect_fast, fill_round_rect, mix, round_rect_path, sk, vgrad};
use crate::theme::Rgb;

pub fn resolve_orientation(cfg: &super::WCfg) -> Orient {
    let wanted = cfg.str("orientation", "auto");
    match wanted.as_str() {
        "up" => return Orient::Up,
        "down" => return Orient::Down,
        "left" => return Orient::Left,
        "right" => return Orient::Right,
        _ => {}
    }
    let pos = cfg.str("position", "center");
    if pos == "middle-left" {
        return Orient::Right;
    }
    if pos == "middle-right" {
        return Orient::Left;
    }
    let portrait = cfg.i64("height", 1) > cfg.i64("width", 1);
    if matches!(pos.as_str(), "top-left" | "bottom-left") && portrait {
        return Orient::Right;
    }
    if matches!(pos.as_str(), "top-right" | "bottom-right") && portrait {
        return Orient::Left;
    }
    if pos.starts_with("top") {
        Orient::Down
    } else {
        Orient::Up
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Orient {
    Up,
    Down,
    Left,
    Right,
}

impl Orient {
    fn vertical(self) -> bool {
        matches!(self, Orient::Up | Orient::Down)
    }
}

const QUIET_GRACE: std::time::Duration = std::time::Duration::from_millis(1200);

#[derive(Default)]
struct QuietGate {
    since: Option<Instant>,
}

impl QuietGate {
    fn update(&mut self, now: Instant, active: bool) -> bool {
        if active {
            self.since = None;
            return true;
        }
        match self.since {
            None => {
                self.since = Some(now);
                true
            }
            Some(t) => now.saturating_duration_since(t) < QUIET_GRACE,
        }
    }
}

fn bar_px(lv: f32, floor: f32, span: f32) -> i32 {
    if lv < floor {
        0
    } else {
        (lv * span).max(2.0).round() as i32
    }
}

enum BarPaint<'a> {
    Flat([u8; 4]),
    Lut(&'a [[u8; 4]]),
    Ramp {
        dark: Rgb,
        light: Rgb,
        alpha: u32,
        span: f32,
    },
}

impl BarPaint<'_> {
    #[inline]
    fn at(&self, d: i32) -> [u8; 4] {
        match self {
            BarPaint::Flat(c) => *c,
            BarPaint::Lut(l) => l[(d.max(0) as usize).min(l.len().saturating_sub(1))],
            BarPaint::Ramp {
                dark,
                light,
                alpha,
                span,
            } => premul(
                mix(*dark, *light, (d as f32 / span).clamp(0.0, 1.0)),
                *alpha,
            ),
        }
    }
}

pub struct Spectrum {
    base: Base,
    audio: Arc<AudioEngine>,
    disp: Vec<f32>,
    peaks: Vec<f32>,
    last_t: Instant,
    quiet: QuietGate,

    prev_px: Vec<i32>,
    lut: Vec<[u8; 4]>,
    lut_key: u64,
    last_dims: (u32, u32),

    wave_pts: Vec<(f32, f32)>,
    wave_poly: Vec<(f32, f32)>,
    wave_lut: Vec<[u8; 4]>,
    wave_lut_key: u64,
    wave_cols: Vec<[u8; 4]>,
    wave_stroke: super::wave::StrokeScratch,
}

impl Spectrum {
    pub fn new(base: Base, shared: &Shared) -> Self {
        let bands = base.cfg.i64("bands", 56).clamp(3, 512) as usize;
        shared.audio.set_bands(bands);
        shared.audio.acquire();
        Self::with_audio(base, Arc::clone(&shared.audio))
    }

    fn with_audio(base: Base, audio: Arc<AudioEngine>) -> Self {
        Spectrum {
            base,
            audio,
            disp: Vec::new(),
            peaks: Vec::new(),
            last_t: Instant::now(),
            quiet: QuietGate::default(),
            prev_px: Vec::new(),
            lut: Vec::new(),
            lut_key: 0,
            last_dims: (0, 0),
            wave_pts: Vec::new(),
            wave_poly: Vec::new(),
            wave_lut: Vec::new(),
            wave_lut_key: 0,
            wave_cols: Vec::new(),
            wave_stroke: Default::default(),
        }
    }

    fn levels(&mut self) -> (Vec<f32>, f32) {
        let (levels, energy) = self.audio.snapshot();
        let n = levels.len();
        if n == 0 {
            return (levels, energy);
        }
        let now = Instant::now();
        let dt = (now - self.last_t).as_secs_f32().clamp(1e-3, 0.25);
        self.last_t = now;

        if self.disp.len() != n {
            self.disp = levels.clone();
        } else {
            let k = 1.0 - (self.base.cfg.f32("smoothing", 0.5) * 0.8).min(0.95);
            for (d, &l) in self.disp.iter_mut().zip(&levels) {
                *d += (l - *d) * k;
            }
        }

        let mut out = self.disp.clone();
        if self.base.cfg.str("freq_direction", "low-first") == "high-first" {
            out.reverse();
        }

        if self.peaks.len() != n {
            self.peaks = out.clone();
        } else {
            let decay = self.base.cfg.f32("peak_decay", 1.4) * dt;
            for (p, &o) in self.peaks.iter_mut().zip(&out) {
                *p = o.max(*p - decay);
            }
        }
        (out, energy)
    }

    fn bars_incremental(&self) -> bool {
        self.base.cfg.str("style", "bars") == "bars"
            && !self.base.cfg.bool("mirror", false)
            && self.base.cfg.f32("vignette", 0.0) <= 0.01
            && self.base.cfg.str("peak_mode", "none") == "none"
    }

    fn band_color(&self, i: usize, n: usize) -> Rgb {
        let axis = self.base.cfg.str("gradient_axis", "amplitude");
        if axis == "frequency" || axis == "both" {
            mix(
                self.base.c1(),
                self.base.c2(),
                i as f32 / (n.max(2) - 1) as f32,
            )
        } else {
            self.base.c1()
        }
    }

    fn draw_vignette_under(&self, pm: &mut Pixmap, lw: f32, lh: f32, xf: Transform) {
        let vig = self.base.cfg.f32("vignette", 0.0);
        if vig <= 0.01 {
            return;
        }
        let a = vig * self.base.alpha();
        let shader = vgrad(lh, lh * 0.35, sk([0.0, 0.0, 0.0], a), sk([0.0; 3], 0.0));
        if let Some(rect) = tiny_skia::Rect::from_xywh(0.0, 0.0, lw, lh) {
            let paint = tiny_skia::Paint {
                shader,
                blend_mode: tiny_skia::BlendMode::DestinationOver,
                anti_alias: false,
                ..tiny_skia::Paint::default()
            };
            pm.fill_path(
                &tiny_skia::PathBuilder::from_rect(rect),
                &paint,
                tiny_skia::FillRule::Winding,
                xf,
                None,
            );
        }
    }

    fn apply_edge_fade(&self, pm: &mut Pixmap, w: u32, h: u32, orient: Orient) {
        let fade = self.base.cfg.f32("edge_fade", 0.10).clamp(0.0, 0.49);
        if fade > 0.005 {
            apply_edge_fade_region(pm, w, h, orient, fade, 0, 0, w, h);
        }
    }

    fn bar_paint(&self, i: usize, n: usize, span_px: usize) -> BarPaint<'_> {
        let alpha = (self.base.alpha().clamp(0.0, 1.0) * 255.0) as u32;
        match self.base.cfg.str("gradient_axis", "amplitude").as_str() {
            "frequency" => BarPaint::Flat(premul(self.band_color(i, n), alpha)),
            "none" => BarPaint::Flat(premul(self.base.c1(), alpha)),
            "both" => {
                let bc = self.band_color(i, n);
                BarPaint::Ramp {
                    dark: mix(bc, [0.0, 0.0, 0.0], 0.32),
                    light: mix(bc, [1.0, 1.0, 1.0], 0.30),
                    alpha,
                    span: span_px.max(1) as f32,
                }
            }
            _ => BarPaint::Lut(&self.lut),
        }
    }

    fn geom(&self, main_len: f32, cross_len: f32, n: usize) -> (f32, f32, f32) {
        let scale = self.base.scale();
        let gap = self.base.cfg.f32("bar_gap", 2.0).max(0.0) * scale;
        let slot = main_len / n as f32;
        let bw_max = self.base.cfg.f32("bar_width_max", 24.0) * scale;
        let bw = (slot - gap).min(bw_max).max(2.0);
        let span = cross_len * 0.96;
        (slot, bw, span)
    }

    fn ensure_lut(&mut self, span_px: usize) {
        let alpha = (self.base.alpha().clamp(0.0, 1.0) * 255.0) as u32;
        let c1 = self.base.c1();
        let key = {
            let mut h = 1469598103934665603u64;
            for v in [c1[0], c1[1], c1[2], self.base.alpha()] {
                h ^= (v * 4096.0) as u64;
                h = h.wrapping_mul(1099511628211);
            }
            h ^= span_px as u64;
            h
        };
        if key == self.lut_key && self.lut.len() == span_px.max(1) {
            return;
        }
        self.lut_key = key;
        let span = span_px.max(1);
        let dark = mix(c1, [0.0, 0.0, 0.0], 0.32);
        let light = mix(c1, [1.0, 1.0, 1.0], 0.30);
        self.lut = (0..span)
            .map(|d| {
                let t = d as f32 / (span - 1).max(1) as f32;
                let c = mix(dark, light, t);
                premul(c, alpha)
            })
            .collect();
    }

    fn render(&mut self, pm: &mut Pixmap, w: u32, h: u32, energy: f32, levels: &[f32]) -> Damage {
        let style = self.base.cfg.str("style", "bars");
        let (wf, hf) = (w as f32, h as f32);

        if style == "ring" {
            self.base.scrim(pm, 0.0, 0.0, wf, hf);
            self.draw_ring(pm, wf, hf, levels, energy);
            return None;
        }
        let orient = resolve_orientation(&self.base.cfg);

        if style == "wave" {
            let (lw, lh) = canon_dims(orient, w, h);
            let xf = orient_transform(orient, w, h);
            self.draw_wave(pm, w, h, orient, levels);
            self.apply_edge_fade(pm, w, h, orient);
            self.draw_vignette_under(pm, lw, lh, xf);
            return None;
        }

        if !self.bars_incremental() {
            self.draw_bars_full(pm, w, h, orient, levels);
            self.apply_edge_fade(pm, w, h, orient);
            let (lw, lh) = canon_dims(orient, w, h);
            self.draw_vignette_under(pm, lw, lh, orient_transform(orient, w, h));
            self.prev_px.clear();
            self.last_dims = (0, 0);
            return None;
        }

        self.draw_bars_incremental(pm, w, h, orient, levels)
    }

    #[allow(clippy::needless_range_loop)]
    fn draw_bars_incremental(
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

    fn draw_bars_full(&mut self, pm: &mut Pixmap, w: u32, h: u32, orient: Orient, levels: &[f32]) {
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

    fn draw_ring(&self, pm: &mut Pixmap, w: f32, h: f32, levels: &[f32], energy: f32) {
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

    fn draw_wave(&mut self, pm: &mut Pixmap, w: u32, h: u32, orient: Orient, levels: &[f32]) {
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
            super::wave::sample_curve(&self.wave_pts, &mut self.wave_poly);
            let proj = wave_proj(orient, w, h);
            super::wave::fill_under(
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
            super::wave::sample_curve(&self.wave_pts, &mut self.wave_poly);
        }
        let r = (self.base.cfg.f32("wave_line_width", 2.0) * 0.5).max(0.25);
        super::wave::stroke_polyline(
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

impl Widget for Spectrum {
    fn refresh_hz(&self) -> u32 {
        30
    }

    fn incremental(&self) -> bool {
        self.bars_incremental()
    }

    fn teardown(&mut self) {
        self.audio.release();
    }

    fn dirty(&mut self) -> bool {
        let (levels, energy) = self.audio.snapshot();
        let peak = levels.iter().copied().fold(0.0f32, f32::max);
        let floor = self.base.cfg.f32("floor_level", 0.04);
        self.quiet
            .update(Instant::now(), energy > 0.004 || peak > floor)
    }

    fn draw(&mut self, pm: &mut Pixmap, w: u32, h: u32, _ctx: &mut DrawCtx) -> Damage {
        let (levels, energy) = self.levels();
        if levels.is_empty() {
            return None;
        }
        self.render(pm, w, h, energy, &levels)
    }
}

fn canon_dims(orient: Orient, w: u32, h: u32) -> (f32, f32) {
    if orient.vertical() {
        (w as f32, h as f32)
    } else {
        (h as f32, w as f32)
    }
}

fn wave_proj(orient: Orient, w: u32, h: u32) -> super::wave::Proj {
    let (w, h) = (w as isize, h as isize);
    let (off, sm, sy) = match orient {
        Orient::Up => (0, 1, w),
        Orient::Down => ((h - 1) * w, 1, -w),
        Orient::Left => (0, w, 1),
        Orient::Right => (w - 1, w, -1),
    };
    super::wave::Proj { off, sm, sy }
}

fn orient_transform(orient: Orient, w: u32, h: u32) -> Transform {
    let (_, lh) = canon_dims(orient, w, h);
    match orient {
        Orient::Up => Transform::identity(),
        Orient::Down => Transform::from_row(1.0, 0.0, 0.0, -1.0, 0.0, h as f32),
        Orient::Left => Transform::from_row(0.0, 1.0, 1.0, 0.0, 0.0, 0.0),
        Orient::Right => Transform::from_row(0.0, 1.0, -1.0, 0.0, lh, 0.0),
    }
}

#[inline]
fn premul(c: Rgb, a: u32) -> [u8; 4] {
    let a = a.min(255);
    let m = |v: f32| ((v.clamp(0.0, 1.0) * 255.0) as u32 * a / 255) as u8;
    [m(c[0]), m(c[1]), m(c[2]), a as u8]
}

#[inline(always)]
fn div255(x: u32) -> u32 {
    let x = x + 1;
    (x + (x >> 8)) >> 8
}

#[inline(always)]
fn over(dst: &mut [u8], s: [u8; 4]) {
    if s[3] == 255 {
        dst.copy_from_slice(&s);
        return;
    }
    let ia = 255 - s[3] as u32;
    for k in 0..4 {
        dst[k] = (s[k] as u32 + div255(dst[k] as u32 * ia)) as u8;
    }
}

#[allow(clippy::too_many_arguments, clippy::chunks_exact_to_as_chunks)]
#[inline]
fn emit_span(
    data: &mut [u8],
    w: i32,
    h: i32,
    orient: Orient,
    a: i32,
    b: i32,
    cross: i32,
    clip: (i32, i32, i32, i32),
    col: [u8; 4],
    opaque: bool,
) {
    if cross < 0 {
        return;
    }
    let (cx0, cy0, cx1, cy1) = clip;
    match orient {
        Orient::Up | Orient::Down => {
            let y = if orient == Orient::Up {
                h - 1 - cross
            } else {
                cross
            };
            if y < cy0.max(0) || y >= cy1.min(h) {
                return;
            }
            let a = a.max(cx0).max(0);
            let b = b.min(cx1).min(w);
            if a >= b {
                return;
            }
            let base = y as usize * w as usize * 4;
            let seg = &mut data[base + a as usize * 4..base + b as usize * 4];
            if opaque {
                for px in seg.chunks_exact_mut(4) {
                    px.copy_from_slice(&col);
                }
            } else {
                for px in seg.chunks_exact_mut(4) {
                    over(px, col);
                }
            }
        }
        Orient::Left | Orient::Right => {
            let x = if orient == Orient::Right {
                cross
            } else {
                w - 1 - cross
            };
            if x < cx0.max(0) || x >= cx1.min(w) {
                return;
            }
            let a = a.max(cy0).max(0);
            let b = b.min(cy1).min(h);
            for y in a..b {
                let idx = (y as usize * w as usize + x as usize) * 4;
                over(&mut data[idx..idx + 4], col);
            }
        }
    }
}

#[inline]
#[cfg(test)]
fn canon_to_px(orient: Orient, main: i32, cross: i32, w: i32, h: i32) -> (i32, i32) {
    match orient {
        Orient::Up => (main, h - 1 - cross),
        Orient::Down => (main, cross),
        Orient::Right => (cross, main),
        Orient::Left => (w - 1 - cross, main),
    }
}

fn canon_rect(
    orient: Orient,
    wf: f32,
    hf: f32,
    m0: f32,
    mw: f32,
    c0: f32,
    ch: f32,
) -> (f32, f32, f32, f32) {
    match orient {
        Orient::Up => (m0, hf - c0 - ch, mw, ch),
        Orient::Down => (m0, c0, mw, ch),
        Orient::Right => (c0, m0, ch, mw),
        Orient::Left => (wf - c0 - ch, m0, ch, mw),
    }
}

fn corner_radius(mode: &str, bw: f32, px: f32, scale: f32) -> f32 {
    match mode {
        "none" => 0.0,
        "full" => (bw / 2.0).min(px / 2.0),
        _ => (bw / 2.0).min(px).min(6.0 * scale),
    }
}

fn clear_region(pm: &mut Pixmap, w: u32, rx: u32, ry: u32, rw: u32, rh: u32) {
    let h = pm.height();
    let data = pm.data_mut();
    let x1 = (rx + rw).min(w);
    let y1 = (ry + rh).min(h);
    for y in ry..y1 {
        let base = (y as usize * w as usize + rx as usize) * 4;
        let end = base + (x1 - rx) as usize * 4;
        data[base..end].fill(0);
    }
}

#[allow(clippy::too_many_arguments)]
fn apply_edge_fade_region(
    pm: &mut Pixmap,
    w: u32,
    h: u32,
    orient: Orient,
    fade: f32,
    rx: u32,
    ry: u32,
    rw: u32,
    rh: u32,
) {
    let (wi, hi) = (w as usize, h as usize);
    let data = pm.data_mut();
    let main_len = if orient.vertical() { wi } else { hi };
    let fw = ((fade * main_len as f32).ceil() as usize).clamp(1, main_len / 2);
    let (x0, y0) = (rx as usize, ry as usize);
    let (x1, y1) = ((rx + rw).min(w) as usize, (ry + rh).min(h) as usize);
    let factor = |m: usize| -> Option<f32> {
        let f = (m.min(main_len - 1 - m) as f32 / fw as f32).clamp(0.0, 1.0);
        (f < 0.999).then_some(f)
    };
    let scale = |px: &mut [u8], f: f32| {
        for v in px.iter_mut() {
            *v = (*v as f32 * f) as u8;
        }
    };
    let zones = [
        (0, (fw + 1).min(main_len)),
        (main_len.saturating_sub(fw + 1), main_len),
    ];
    for (m0, m1) in zones {
        if orient.vertical() {
            let (a, b) = (m0.max(x0), m1.min(x1));
            for y in y0..y1 {
                for x in a..b {
                    if let Some(f) = factor(x) {
                        let i = (y * wi + x) * 4;
                        scale(&mut data[i..i + 4], f);
                    }
                }
            }
        } else {
            let (a, b) = (m0.max(y0), m1.min(y1));
            for y in a..b {
                if let Some(f) = factor(y) {
                    let (i, j) = ((y * wi + x0) * 4, (y * wi + x1) * 4);
                    scale(&mut data[i..j], f);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::WCfg;
    use serde_json::Map;

    fn cfg(pairs: &[(&str, serde_json::Value)]) -> WCfg {
        let mut m = Map::new();
        for (k, v) in pairs {
            m.insert(k.to_string(), v.clone());
        }
        WCfg(m)
    }

    #[test]
    fn orientation_from_position() {
        assert_eq!(
            resolve_orientation(&cfg(&[("position", "bottom-center".into())])),
            Orient::Up
        );
        assert_eq!(
            resolve_orientation(&cfg(&[("position", "top-left".into())])),
            Orient::Down
        );
        assert_eq!(
            resolve_orientation(&cfg(&[("position", "middle-right".into())])),
            Orient::Left
        );
        assert_eq!(
            resolve_orientation(&cfg(&[
                ("position", "bottom-left".into()),
                ("width", 200.into()),
                ("height", 1000.into())
            ])),
            Orient::Right
        );
        assert_eq!(
            resolve_orientation(&cfg(&[("orientation", "down".into())])),
            Orient::Down
        );
    }

    #[test]
    fn canon_mapping_roundtrips_edges() {
        assert_eq!(canon_to_px(Orient::Up, 3, 0, 10, 8), (3, 7));
        assert_eq!(canon_to_px(Orient::Down, 3, 0, 10, 8), (3, 0));
        assert_eq!(canon_to_px(Orient::Right, 3, 0, 10, 8), (0, 3));
        assert_eq!(canon_to_px(Orient::Left, 3, 0, 10, 8), (9, 3));
    }

    #[test]
    fn quiet_gate_stops_after_grace() {
        let t0 = Instant::now();
        let mut g = QuietGate::default();
        assert!(g.update(t0, true));
        assert!(g.update(t0, false));
        assert!(g.update(t0 + std::time::Duration::from_millis(1000), false));
        assert!(!g.update(t0 + std::time::Duration::from_millis(1300), false));
        assert!(!g.update(t0 + std::time::Duration::from_secs(60), false));
        assert!(g.update(t0 + std::time::Duration::from_secs(61), true));
        assert!(g.update(t0 + std::time::Duration::from_secs(61), false));
    }

    #[test]
    fn bar_scaling() {
        assert_eq!(bar_px(0.01, 0.04, 200.0), 0);
        assert_eq!(bar_px(0.04, 0.04, 200.0), 8);
        assert_eq!(bar_px(0.045, 0.04, 20.0), 2);
        assert_eq!(bar_px(1.0, 0.04, 211.2), 211);
        assert_eq!(corner_radius("none", 10.0, 50.0, 1.0), 0.0);
        assert_eq!(corner_radius("top", 20.0, 3.0, 1.0), 3.0);
        assert_eq!(corner_radius("full", 10.0, 50.0, 1.0), 5.0);
    }

    #[test]
    fn div255_is_exact() {
        for x in [0u32, 1, 128, 255, 254 * 255, 65535] {
            assert_eq!(div255(x), x / 255, "x={x}");
        }
    }

    fn fnv(data: &[u8]) -> u64 {
        let mut h = 0xcbf29ce484222325u64;
        for &b in data {
            h ^= b as u64;
            h = h.wrapping_mul(0x100000001b3);
        }
        h
    }

    fn test_levels(n: usize, phase: f32) -> Vec<f32> {
        (0..n)
            .map(|i| {
                let x = i as f32;
                (0.5 + 0.28 * (x * 0.37 + phase).sin() + 0.2 * (x * 0.11 - phase).cos())
                    .clamp(0.0, 1.0)
            })
            .collect()
    }

    fn render_hash(name: &str, pairs: &[(&str, serde_json::Value)], w: u32, h: u32) -> u64 {
        let base = Base::new(&cfg(pairs).0, &serde_json::Map::new());
        let bands = base.cfg.i64("bands", 56) as usize;
        let audio = AudioEngine::new();
        let mut sp = Spectrum::with_audio(base, Arc::clone(&audio));
        let mut text = crate::text::TextEngine::new();
        let mut pm = Pixmap::new(w, h).unwrap();
        for f in 0..4 {
            audio.set_test_levels(&test_levels(bands, f as f32 * 0.9), 0.5);
            if !sp.incremental() {
                pm.fill(tiny_skia::Color::TRANSPARENT);
            }
            let mut ctx = DrawCtx {
                text: &mut text,
                frame: f,
            };
            sp.draw(&mut pm, w, h, &mut ctx);
        }
        if let Ok(dir) = std::env::var("CW_DUMP_DIR") {
            let _ = pm.save_png(format!("{dir}/{name}.png"));
        }
        fnv(pm.data())
    }

    fn golden(name: &str, got: u64, want: u64) {
        assert_eq!(
            got, want,
            "render `{name}` changed: hash {got:#018x} (expected {want:#018x}). \
             If the change is intended, update the golden hash."
        );
    }

    #[test]
    fn render_wave_golden() {
        let h = render_hash(
            "wave",
            &[
                ("style", "wave".into()),
                ("bands", 80.into()),
                ("color1", "#FFBE6F".into()),
                ("color2", "#DC8ADD".into()),
                ("wave_fill_opacity", 0.25.into()),
                ("position", "middle-right".into()),
            ],
            840,
            860,
        );
        golden("wave", h, GOLDEN_WAVE);
    }

    #[test]
    fn render_bars_golden() {
        let h = render_hash(
            "bars",
            &[("bands", 56.into()), ("position", "bottom-center".into())],
            1400,
            220,
        );
        golden("bars", h, GOLDEN_BARS);
    }

    #[test]
    fn render_bars_full_golden() {
        let h = render_hash(
            "bars_mirror",
            &[
                ("bands", 40.into()),
                ("mirror", true.into()),
                ("position", "bottom-center".into()),
            ],
            800,
            300,
        );
        golden("bars_mirror", h, GOLDEN_BARS_MIRROR);
    }

    #[test]
    fn render_ring_golden() {
        let h = render_hash(
            "ring",
            &[("style", "ring".into()), ("bands", 64.into())],
            400,
            400,
        );
        golden("ring", h, GOLDEN_RING);
    }

    fn alpha_mass(pm: &Pixmap, x0: u32, x1: u32) -> u64 {
        let w = pm.width() as usize;
        let mut sum = 0u64;
        for row in pm.data().chunks_exact(w * 4) {
            for a in row[x0 as usize * 4..x1 as usize * 4]
                .iter()
                .skip(3)
                .step_by(4)
            {
                sum += *a as u64;
            }
        }
        sum
    }

    fn render_pm(pairs: &[(&str, serde_json::Value)], w: u32, h: u32) -> Pixmap {
        let base = Base::new(&cfg(pairs).0, &serde_json::Map::new());
        let bands = base.cfg.i64("bands", 56) as usize;
        let audio = AudioEngine::new();
        let mut sp = Spectrum::with_audio(base, Arc::clone(&audio));
        let mut text = crate::text::TextEngine::new();
        let mut pm = Pixmap::new(w, h).unwrap();
        audio.set_test_levels(&test_levels(bands, 0.4), 0.5);
        let mut ctx = DrawCtx {
            text: &mut text,
            frame: 0,
        };
        sp.draw(&mut pm, w, h, &mut ctx);
        pm
    }

    #[test]
    #[ignore]
    fn bench_wave() {
        let base = Base::new(
            &cfg(&[
                ("style", "wave".into()),
                ("position", "middle-right".into()),
                ("bands", 76.into()),
                ("edge_fade", 0.16.into()),
                ("wave_fill_opacity", 0.25.into()),
            ])
            .0,
            &serde_json::Map::new(),
        );
        let audio = AudioEngine::new();
        let mut sp = Spectrum::with_audio(base, Arc::clone(&audio));
        let mut text = crate::text::TextEngine::new();
        let (w, h) = (840u32, 860u32);
        let mut pm = Pixmap::new(w, h).unwrap();
        let n = 200;
        let t = Instant::now();
        for f in 0..n {
            audio.set_test_levels(&test_levels(76, f as f32 * 0.3), 0.5);
            pm.fill(tiny_skia::Color::TRANSPARENT);
            let mut ctx = DrawCtx {
                text: &mut text,
                frame: f,
            };
            sp.draw(&mut pm, w, h, &mut ctx);
        }
        eprintln!(
            "wave total : {:.2} ms/img",
            t.elapsed().as_secs_f64() * 1e3 / n as f64
        );
        let lv = test_levels(76, 0.3);
        let t = Instant::now();
        for _ in 0..n {
            pm.fill(tiny_skia::Color::TRANSPARENT);
            sp.draw_wave(&mut pm, w, h, Orient::Left, &lv);
        }
        eprintln!(
            "  draw_wave : {:.2} ms/img",
            t.elapsed().as_secs_f64() * 1e3 / n as f64
        );
        let t = Instant::now();
        for _ in 0..n {
            sp.apply_edge_fade(&mut pm, w, h, Orient::Left);
        }
        eprintln!(
            "  edge_fade : {:.2} ms/img",
            t.elapsed().as_secs_f64() * 1e3 / n as f64
        );
        let t = Instant::now();
        for _ in 0..n {
            pm.fill(tiny_skia::Color::TRANSPARENT);
        }
        eprintln!(
            "  clear     : {:.2} ms/img",
            t.elapsed().as_secs_f64() * 1e3 / n as f64
        );
    }

    #[test]
    fn dump_parity_frames() {
        let Ok(dir) = std::env::var("CW_DUMP_DIR") else {
            return;
        };
        for style in ["wave", "bars"] {
            for orient in ["up", "down", "left", "right"] {
                for mirror in [false, true] {
                    if style == "wave" && mirror {
                        continue;
                    }
                    let pm = render_pm(
                        &[
                            ("style", style.into()),
                            ("orientation", orient.into()),
                            ("bands", 76.into()),
                            ("mirror", mirror.into()),
                            ("edge_fade", 0.16.into()),
                            ("glow_mode", "none".into()),
                            ("color1", "#FFBE6F".into()),
                            ("color2", "#DC8ADD".into()),
                            ("wave_fill_opacity", 0.25.into()),
                            ("vignette", 0.0.into()),
                            ("floor_level", 0.02.into()),
                        ],
                        420,
                        430,
                    );
                    let m = if mirror { "_mirror" } else { "" };
                    pm.save_png(format!("{dir}/rs_{style}_{orient}{m}.png"))
                        .unwrap();
                }
            }
        }
    }

    #[test]
    fn left_orientation_is_glued_to_right_edge() {
        for style in ["wave", "bars"] {
            let user = [
                ("style", style.into()),
                ("position", "middle-right".into()),
                ("bands", 76.into()),
                ("edge_fade", 0.16.into()),
                ("glow_mode", "none".into()),
            ];
            let pm = render_pm(&user, 420, 430);
            let (left, right) = (alpha_mass(&pm, 0, 140), alpha_mass(&pm, 280, 420));
            assert!(
                right * 2 > left * 3,
                "{style}: masse droite {right} vs gauche {left}"
            );
            let w = pm.width() as usize;
            let col = |x: usize| {
                (0..pm.height() as usize)
                    .filter(|&y| pm.data()[(y * w + x) * 4 + 3] > 0)
                    .count()
            };
            assert!(col(w - 12) > 200, "{style}: right edge too empty");
            assert!(col(2) < col(w - 12) / 2, "{style}: left edge too crowded");

            let mut mirrored = user.to_vec();
            mirrored[1] = ("position", "middle-left".into());
            let pm = render_pm(&mirrored, 420, 430);
            let (left, right) = (alpha_mass(&pm, 0, 140), alpha_mass(&pm, 280, 420));
            assert!(left * 2 > right * 3, "{style} middle-left");
        }
    }

    #[test]
    fn down_orientation_is_glued_to_top() {
        let pm = render_pm(
            &[
                ("style", "wave".into()),
                ("position", "top-center".into()),
                ("bands", 60.into()),
            ],
            500,
            200,
        );
        let w = 500usize;
        let mass = |y0: usize, y1: usize| -> u64 {
            (y0..y1)
                .map(|y| {
                    (0..w)
                        .map(|x| pm.data()[(y * w + x) * 4 + 3] as u64)
                        .sum::<u64>()
                })
                .sum()
        };
        assert!(mass(0, 60) * 2 > mass(140, 200) * 3);
    }

    #[test]
    fn resolve_orientation_table() {
        use Orient::*;
        let landscape = |pos: &str| {
            resolve_orientation(&cfg(&[
                ("position", pos.into()),
                ("width", 800.into()),
                ("height", 200.into()),
            ]))
        };
        let portrait = |pos: &str| {
            resolve_orientation(&cfg(&[
                ("position", pos.into()),
                ("width", 200.into()),
                ("height", 800.into()),
            ]))
        };
        let table = [
            ("top-left", Down, Right),
            ("top-center", Down, Down),
            ("top-right", Down, Left),
            ("middle-left", Right, Right),
            ("center", Up, Up),
            ("middle-right", Left, Left),
            ("bottom-left", Up, Right),
            ("bottom-center", Up, Up),
            ("bottom-right", Up, Left),
        ];
        for (pos, land, port) in table {
            assert_eq!(landscape(pos), land, "{pos} landscape");
            assert_eq!(portrait(pos), port, "{pos} portrait");
        }
        assert_eq!(
            resolve_orientation(&cfg(&[
                ("position", "middle-right".into()),
                ("orientation", "auto".into()),
                ("width", 840.into()),
                ("height", 860.into()),
            ])),
            Left
        );
        for (name, o) in [("up", Up), ("down", Down), ("left", Left), ("right", Right)] {
            for (pos, _, _) in table {
                let c = cfg(&[("position", pos.into()), ("orientation", name.into())]);
                assert_eq!(resolve_orientation(&c), o);
            }
        }
    }

    #[test]
    fn orient_transform_matches_v1_matrices() {
        let apply = |o: Orient, x: f32, y: f32, w: u32, h: u32| {
            let t = orient_transform(o, w, h);
            (t.sx * x + t.kx * y + t.tx, t.ky * x + t.sy * y + t.ty)
        };
        assert_eq!(apply(Orient::Up, 3.0, 5.0, 10, 8), (3.0, 5.0));
        assert_eq!(apply(Orient::Down, 3.0, 5.0, 10, 8), (3.0, 3.0));
        assert_eq!(apply(Orient::Left, 3.0, 5.0, 10, 8), (5.0, 3.0));
        assert_eq!(apply(Orient::Right, 3.0, 5.0, 10, 8), (5.0, 3.0));
        assert_eq!(apply(Orient::Left, 2.0, 10.0, 10, 8).0, 10.0);
        assert_eq!(apply(Orient::Right, 2.0, 10.0, 10, 8).0, 0.0);
        assert_eq!(canon_dims(Orient::Left, 840, 860), (860.0, 840.0));
    }

    const GOLDEN_WAVE: u64 = 0x633e739c277890f9;
    const GOLDEN_BARS: u64 = 0xdb05ca8085857d85;
    const GOLDEN_BARS_MIRROR: u64 = 0xac100d8730dfa5a0;
    const GOLDEN_RING: u64 = 0x240141589a69e70e;
}
