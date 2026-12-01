//! Text layout and rendering with `cosmic-text` (pure Rust).

use cosmic_text::{
    Attrs, AttrsList, BufferLine, Family, FontSystem, LayoutGlyph, LineEnding, Shaping, SwashCache,
    Weight,
};
use std::collections::HashMap;
use tiny_skia::Pixmap;

use crate::theme::{Rgb, RoleSpec};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Align {
    Left,
    Center,
    Right,
}

pub struct Line {
    glyphs: Vec<(LayoutGlyph, f32)>, // glyph + x correction
    pub width: f32,
    pub height: f32,
    pub ascent: f32,
}

impl Line {
    pub fn size(&self) -> (f32, f32) {
        (self.width, self.height)
    }
}

pub struct TextEngine {
    fs: FontSystem,
    cache: SwashCache,
    digit_adv: HashMap<(String, u16, u32), f32>,
}

impl Default for TextEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl TextEngine {
    pub fn new() -> Self {
        TextEngine {
            fs: FontSystem::new(),
            cache: SwashCache::new(),
            digit_adv: HashMap::new(),
        }
    }

    fn attrs<'a>(family: &'a str, weight: u16) -> Attrs<'a> {
        Attrs::new()
            .family(Family::Name(family))
            .weight(Weight(weight))
    }

    fn digit_advance(&mut self, spec: &RoleSpec) -> f32 {
        let key = (
            spec.family.clone(),
            spec.weight,
            spec.size.to_bits() & !0xFFFF,
        );
        if let Some(v) = self.digit_adv.get(&key) {
            return *v;
        }
        let attrs = Self::attrs(&spec.family, spec.weight);
        let mut bl = BufferLine::new(
            "0123456789",
            LineEnding::None,
            AttrsList::new(attrs),
            Shaping::Advanced,
        );
        let mut max = 0.0f32;
        if let Some(line) = bl
            .layout(
                &mut self.fs,
                spec.size,
                None,
                cosmic_text::Wrap::None,
                None,
                8,
            )
            .first()
        {
            for g in &line.glyphs {
                max = max.max(g.w);
            }
        }
        self.digit_adv.insert(key, max);
        max
    }

    pub fn layout(
        &mut self,
        text: &str,
        spec: &RoleSpec,
        numeric: bool,
        max_width: Option<f32>,
    ) -> Line {
        let shown = if spec.upper {
            text.to_uppercase()
        } else {
            text.to_string()
        };
        let shown = shown.replace(['\n', '\r'], " ");

        let mut line = self.layout_raw(&shown, spec, numeric);
        if let Some(mw) = max_width {
            if line.width > mw && !shown.is_empty() {
                line = self.ellipsize(&shown, spec, numeric, mw);
            }
        }
        line
    }

    fn ellipsize(&mut self, text: &str, spec: &RoleSpec, numeric: bool, max_width: f32) -> Line {
        let chars: Vec<char> = text.chars().collect();
        let (mut lo, mut hi) = (0usize, chars.len());
        let mut best = self.layout_raw("…", spec, numeric);
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            let mut candidate: String = chars[..mid].iter().collect();
            candidate.push('…');
            let l = self.layout_raw(&candidate, spec, numeric);
            if l.width <= max_width {
                best = l;
                lo = mid;
            } else {
                hi = mid - 1;
            }
        }
        best
    }

    fn layout_raw(&mut self, text: &str, spec: &RoleSpec, numeric: bool) -> Line {
        let attrs = Self::attrs(&spec.family, spec.weight);
        let mut bl = BufferLine::new(
            text,
            LineEnding::None,
            AttrsList::new(attrs),
            Shaping::Advanced,
        );
        let digit_w = if numeric {
            self.digit_advance(spec)
        } else {
            0.0
        };
        let tracking = spec.tracking * spec.size;

        let laid = bl.layout(
            &mut self.fs,
            spec.size,
            None,
            cosmic_text::Wrap::None,
            None,
            8,
        );
        let Some(first) = laid.first() else {
            return Line {
                glyphs: Vec::new(),
                width: 0.0,
                height: spec.size,
                ascent: spec.size,
            };
        };
        let ascent = first.max_ascent;
        let height = first.max_ascent + first.max_descent;

        let mut glyphs = Vec::with_capacity(first.glyphs.len());
        let mut pen = 0.0f32;
        for g in &first.glyphs {
            let is_digit = text[g.start..g.end.min(text.len())]
                .chars()
                .next()
                .map(|c| c.is_ascii_digit())
                .unwrap_or(false);
            let (cell, centering) = if numeric && is_digit && digit_w > 0.0 {
                (digit_w, (digit_w - g.w) * 0.5)
            } else {
                (g.w, 0.0)
            };
            glyphs.push((g.clone(), pen + centering - g.x));
            pen += cell + tracking;
        }
        let width = if glyphs.is_empty() {
            0.0
        } else {
            (pen - tracking).max(0.0)
        };

        Line {
            glyphs,
            width,
            height,
            ascent,
        }
    }

    pub fn measure(
        &mut self,
        text: &str,
        spec: &RoleSpec,
        numeric: bool,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        self.layout(text, spec, numeric, max_width).size()
    }

    pub fn draw_line(
        &mut self,
        pm: &mut Pixmap,
        line: &Line,
        x: f32,
        y: f32,
        col: Rgb,
        alpha: f32,
    ) {
        if alpha <= 0.002 {
            return;
        }
        let baseline = y + line.ascent;
        let (r, g, b) = (
            (col[0].clamp(0.0, 1.0) * 255.0) as u8,
            (col[1].clamp(0.0, 1.0) * 255.0) as u8,
            (col[2].clamp(0.0, 1.0) * 255.0) as u8,
        );
        let base = cosmic_text::Color::rgba(r, g, b, 255);
        let w = pm.width() as i32;
        let h = pm.height() as i32;
        let px = pm.pixels_mut();

        for (glyph, dx) in &line.glyphs {
            let phys = glyph.physical((x + dx, baseline), 1.0);
            let fs = &mut self.fs;
            self.cache
                .with_pixels(fs, phys.cache_key, base, |gx, gy, c| {
                    let ax = phys.x + gx;
                    let ay = phys.y + gy;
                    if ax < 0 || ay < 0 || ax >= w || ay >= h {
                        return;
                    }
                    let a = c.a() as f32 / 255.0 * alpha;
                    if a <= 0.001 {
                        return;
                    }
                    blend(&mut px[(ay * w + ax) as usize], c.r(), c.g(), c.b(), a);
                });
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        pm: &mut Pixmap,
        text: &str,
        x: f32,
        y: f32,
        spec: &RoleSpec,
        col: Rgb,
        align: Align,
        alpha: f32,
        numeric: bool,
        max_width: Option<f32>,
        shadow_mode: &str,
    ) -> (f32, f32) {
        let line = self.layout(text, spec, numeric, max_width);
        let x = match align {
            Align::Center => x - line.width / 2.0,
            Align::Right => x - line.width,
            Align::Left => x,
        };

        match shadow_mode {
            "outline" => {
                const R: f32 = 1.2;
                for i in 0..8 {
                    let a = i as f32 * std::f32::consts::FRAC_PI_4;
                    self.draw_line(
                        pm,
                        &line,
                        x + a.cos() * R,
                        y + a.sin() * R,
                        [0.0, 0.0, 0.0],
                        0.55 * alpha / 2.2,
                    );
                }
            }
            "soft" => {
                self.draw_line(pm, &line, x, y + 1.5, [0.0, 0.0, 0.0], 0.55 * alpha);
            }
            _ => {}
        }

        self.draw_line(pm, &line, x, y, col, alpha);
        (line.width, line.height)
    }

    #[allow(dead_code)]
    pub fn font_system(&mut self) -> &mut FontSystem {
        &mut self.fs
    }

    #[allow(dead_code)]
    pub fn draw_buffer(
        &mut self,
        pm: &mut Pixmap,
        buffer: &cosmic_text::Buffer,
        x: f32,
        y: f32,
        col: Rgb,
        alpha: f32,
    ) {
        let (r, g, b) = (
            (col[0].clamp(0.0, 1.0) * 255.0) as u8,
            (col[1].clamp(0.0, 1.0) * 255.0) as u8,
            (col[2].clamp(0.0, 1.0) * 255.0) as u8,
        );
        let base = cosmic_text::Color::rgba(r, g, b, 255);
        let w = pm.width() as i32;
        let h = pm.height() as i32;
        let px = pm.pixels_mut();
        let fs = &mut self.fs;
        let cache = &mut self.cache;

        for run in buffer.layout_runs() {
            for glyph in run.glyphs.iter() {
                let phys = glyph.physical((x, y + run.line_y), 1.0);
                let color = glyph.color_opt.unwrap_or(base);
                cache.with_pixels(fs, phys.cache_key, color, |gx, gy, c| {
                    let ax = phys.x + gx;
                    let ay = phys.y + gy;
                    if ax < 0 || ay < 0 || ax >= w || ay >= h {
                        return;
                    }
                    let a = c.a() as f32 / 255.0 * alpha;
                    if a <= 0.001 {
                        return;
                    }
                    blend(&mut px[(ay * w + ax) as usize], c.r(), c.g(), c.b(), a);
                });
            }
        }
    }
}

#[inline]
fn blend(dst: &mut tiny_skia::PremultipliedColorU8, r: u8, g: u8, b: u8, a: f32) {
    let sa = a.clamp(0.0, 1.0);
    let inv = 1.0 - sa;
    let sr = r as f32 / 255.0 * sa;
    let sg = g as f32 / 255.0 * sa;
    let sb = b as f32 / 255.0 * sa;
    let dr = dst.red() as f32 / 255.0;
    let dg = dst.green() as f32 / 255.0;
    let db = dst.blue() as f32 / 255.0;
    let da = dst.alpha() as f32 / 255.0;
    let na = sa + da * inv;
    let to_u8 = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    // `new` returns None if a component exceeds alpha: the values above are
    // premultiplied and bounded, but rounding can overshoot by one unit, so
    // clamp explicitly.
    let na8 = to_u8(na);
    let r8 = to_u8(sr + dr * inv).min(na8);
    let g8 = to_u8(sg + dg * inv).min(na8);
    let b8 = to_u8(sb + db * inv).min(na8);
    if let Some(p) = tiny_skia::PremultipliedColorU8::from_rgba(r8, g8, b8, na8) {
        *dst = p;
    }
}
