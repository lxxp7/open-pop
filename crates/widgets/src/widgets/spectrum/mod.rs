mod bars;
mod ring;
mod wave;

use std::sync::Arc;
use std::time::Instant;

use tiny_skia::{Pixmap, Transform};

use super::{Base, Damage, DrawCtx, Shared, Widget};
use crate::audio::AudioEngine;
use crate::render::{mix, sk, vgrad};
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
mod tests;
