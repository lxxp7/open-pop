//! Key geometry (computation + hit test) and `tiny-skia` / `cosmic-text` drawing. Pure: no Wayland or xkb access (labels arrive ready-made in [`KeyView`]).

use std::collections::HashMap;

use cosmic_text::fontdb;
use cosmic_text::{Attrs, Buffer, Family, FontSystem, Metrics, Shaping, SwashCache, Weight};
use tiny_skia::{Color, FillRule, Paint, Path, PathBuilder, Pixmap, Stroke, Transform};

use crate::layout::{self, Look, Row};
use crate::theme::Theme;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KeyRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl KeyRect {
    pub fn contains(&self, px: f32, py: f32, slop: f32) -> bool {
        px >= self.x - slop
            && px <= self.x + self.w + slop
            && py >= self.y - slop
            && py <= self.y + self.h + slop
    }

    fn center(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
}

pub fn pad_and_gap(height: f32) -> (f32, f32) {
    ((height * 0.035).max(6.0), (height * 0.014).max(4.0))
}

/// Key rectangles (in flattened row order) for a `width` x `height` surface (logical px).
pub fn compute(rows: &[Row], width: f32, height: f32) -> Vec<KeyRect> {
    let (pad, gap) = pad_and_gap(height);
    let n = layout::MAX_ROWS as f32;
    let row_h = ((height - 2.0 * pad - gap * (n - 1.0)) / n).max(8.0);
    let block_h = rows.len() as f32 * row_h + gap * (rows.len() as f32 - 1.0).max(0.0);
    let y0 = ((height - block_h) / 2.0).max(0.0);
    let page_w = layout::page_width(rows).max(1.0);
    // A key is never wider than ~1.8 times its height: the numpad does not stretch across the whole screen.
    let unit = ((width - 2.0 * pad) / page_w).min(row_h * 1.8).max(4.0);

    let mut out = Vec::new();
    for (ri, row) in rows.iter().enumerate() {
        let rw = layout::row_width(row);
        // An almost full row is justified to the page width.
        let stretch = if rw >= 0.8 * page_w { page_w / rw } else { 1.0 };
        let total = rw * stretch * unit;
        let mut x = (width - total) / 2.0;
        let y = y0 + ri as f32 * (row_h + gap);
        for key in row {
            let w = key.w * stretch * unit;
            out.push(KeyRect {
                x: x + gap / 2.0,
                y,
                w: (w - gap).max(1.0),
                h: row_h,
            });
            x += w;
        }
    }
    out
}

/// Key hit by a point: the key containing the point, else the nearest within the `slop` margin (gaps do not "lose" the tap).
pub fn hit(rects: &[KeyRect], px: f32, py: f32, slop: f32) -> Option<usize> {
    if let Some(i) = rects.iter().position(|r| r.contains(px, py, 0.0)) {
        return Some(i);
    }
    rects
        .iter()
        .enumerate()
        .filter(|(_, r)| r.contains(px, py, slop))
        .min_by(|(_, a), (_, b)| {
            let d = |r: &KeyRect| {
                let (cx, cy) = r.center();
                (cx - px).powi(2) + (cy - py).powi(2)
            };
            d(a).total_cmp(&d(b))
        })
        .map(|(i, _)| i)
}

#[derive(Clone, Debug, PartialEq)]
pub struct KeyView {
    pub rect: KeyRect,
    pub label: String,
    pub hint: Option<String>,
    pub look: Look,
    pub pressed: bool,
    pub active: bool,
    pub locked: bool,
}

fn round_rect(r: KeyRect, radius: f32) -> Option<Path> {
    let (x, y, w, h) = (r.x, r.y, r.w, r.h);
    let rad = radius.min(w / 2.0).min(h / 2.0);
    let k = 0.552_284_8 * rad;
    let mut pb = PathBuilder::new();
    pb.move_to(x + rad, y);
    pb.line_to(x + w - rad, y);
    pb.cubic_to(x + w - rad + k, y, x + w, y + rad - k, x + w, y + rad);
    pb.line_to(x + w, y + h - rad);
    pb.cubic_to(
        x + w,
        y + h - rad + k,
        x + w - rad + k,
        y + h,
        x + w - rad,
        y + h,
    );
    pb.line_to(x + rad, y + h);
    pb.cubic_to(x + rad - k, y + h, x, y + h - rad + k, x, y + h - rad);
    pb.line_to(x, y + rad);
    pb.cubic_to(x, y + rad - k, x + rad - k, y, x + rad, y);
    pb.close();
    pb.finish()
}

fn paint(c: Color) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(c);
    p.anti_alias = true;
    p
}

fn blend(dst: &mut tiny_skia::PremultipliedColorU8, r: u8, g: u8, b: u8, a: f32) {
    let sa = a.clamp(0.0, 1.0);
    let inv = 1.0 - sa;
    let f = |s: u8, d: u8| ((s as f32 * sa + d as f32 * inv).round() as u32).min(255) as u8;
    let na = ((sa * 255.0 + dst.alpha() as f32 * inv).round() as u32).min(255) as u8;
    let (r8, g8, b8) = (
        f(r, dst.red()).min(na),
        f(g, dst.green()).min(na),
        f(b, dst.blue()).min(na),
    );
    if let Some(p) = tiny_skia::PremultipliedColorU8::from_rgba(r8, g8, b8, na) {
        *dst = p;
    }
}

/// Font files kept (in order of preference): the keyboard only needs a readable sans-serif, symbols (⌫ ⇧ →) and emoji. Loading the ~700 system fonts would cost ~40 MB more.
const FONT_FILES: &[&str] = &[
    "NotoSans-Regular.ttf",
    "NotoSans-Bold.ttf",
    "NotoSansSymbols-Regular.ttf",
    "NotoSansSymbols2-Regular.ttf",
    "NotoSansMath-Regular.ttf",
    "NotoColorEmoji.ttf",
    "FiraSans-Regular.otf",
    "FiraSans-SemiBold.otf",
    "DejaVuSans.ttf",
    "DejaVuSans-Bold.ttf",
    "LiberationSans-Regular.ttf",
    "LiberationSans-Bold.ttf",
];

fn collect_fonts(dir: &std::path::Path, depth: u32, out: &mut Vec<std::path::PathBuf>) {
    let Ok(rd) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in rd.flatten() {
        let path = entry.path();
        let Ok(ft) = entry.file_type() else {
            continue;
        };
        if ft.is_dir() {
            if depth > 0 {
                collect_fonts(&path, depth - 1, out);
            }
        } else if path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|n| FONT_FILES.contains(&n))
        {
            out.push(path);
        }
    }
}

/// Reduced font database; falls back to all system fonts if none of the expected fonts is installed.
fn font_system() -> FontSystem {
    let mut files = Vec::new();
    for root in [
        std::path::PathBuf::from("/usr/share/fonts"),
        common::xdg::data_home().join("fonts"),
    ] {
        collect_fonts(&root, 3, &mut files);
    }
    let mut db = fontdb::Database::new();
    for f in &files {
        let _ = db.load_font_file(f);
    }
    if db.is_empty() {
        db.load_system_fonts();
    } else if let Some(fam) = ["Noto Sans", "Fira Sans", "DejaVu Sans", "Liberation Sans"]
        .into_iter()
        .find(|f| {
            db.faces()
                .any(|face| face.families.iter().any(|(n, _)| n == f))
        })
    {
        db.set_sans_serif_family(fam);
    }
    let locale = std::env::var("LANG")
        .ok()
        .and_then(|l| l.split('.').next().map(|s| s.replace('_', "-")))
        .filter(|l| !l.is_empty() && l != "C")
        .unwrap_or_else(|| "en-US".to_string());
    FontSystem::new_with_locale_and_db(locale, db)
}

/// Text engine (cosmic-text). Expensive to create (system font inventory): the daemon only keeps it while the keyboard is visible.
pub struct Painter {
    fs: FontSystem,
    cache: SwashCache,
    /// Already laid out labels: shaping costs far more than drawing, and the keyboard redraws the same texts.
    labels: HashMap<(String, u32, bool), (Buffer, f32)>,
}

impl Default for Painter {
    fn default() -> Self {
        Self::new()
    }
}

impl Painter {
    pub fn new() -> Painter {
        Painter {
            fs: font_system(),
            cache: SwashCache::new(),
            labels: HashMap::new(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub fn text_centered(
        &mut self,
        pm: &mut Pixmap,
        text: &str,
        cx: f32,
        cy: f32,
        size: f32,
        color: Color,
        bold: bool,
    ) -> f32 {
        if text.is_empty() {
            return 0.0;
        }
        let metrics = Metrics::new(size, size * 1.25);
        let Painter { fs, cache, labels } = self;
        let key = (text.to_string(), size.to_bits(), bold);
        if !labels.contains_key(&key) {
            if labels.len() > 800 {
                labels.clear();
            }
            let mut buf = Buffer::new(fs, metrics);
            buf.set_size(fs, Some(size * 40.0), Some(size * 2.0));
            let attrs = Attrs::new().family(Family::SansSerif).weight(if bold {
                Weight::SEMIBOLD
            } else {
                Weight::NORMAL
            });
            buf.set_text(fs, text, attrs, Shaping::Advanced);
            buf.shape_until_scroll(fs, false);
            let width = buf.layout_runs().map(|r| r.line_w).fold(0.0_f32, f32::max);
            labels.insert(key.clone(), (buf, width));
        }
        let Some((buf, width)) = labels.get(&key) else {
            return 0.0;
        };
        let width = *width;
        let x0 = cx - width / 2.0;
        let y0 = cy - metrics.line_height / 2.0;
        let (w, h) = (pm.width() as i32, pm.height() as i32);
        let base = cosmic_text::Color::rgba(
            (color.red() * 255.0) as u8,
            (color.green() * 255.0) as u8,
            (color.blue() * 255.0) as u8,
            255,
        );
        let alpha = color.alpha();
        let px = pm.pixels_mut();
        buf.draw(fs, cache, base, |gx, gy, gw, gh, c| {
            let a = c.a() as f32 / 255.0 * alpha;
            if a <= 0.003 {
                return;
            }
            for yy in gy..gy + gh as i32 {
                for xx in gx..gx + gw as i32 {
                    let ax = xx + x0.round() as i32;
                    let ay = yy + y0.round() as i32;
                    if ax < 0 || ay < 0 || ax >= w || ay >= h {
                        continue;
                    }
                    blend(&mut px[(ay * w + ax) as usize], c.r(), c.g(), c.b(), a);
                }
            }
        });
        width
    }
}

fn font_size(label: &str, key_h: f32, key_w: f32) -> f32 {
    let n = label.chars().count();
    let base = key_h * if n <= 1 { 0.42 } else { 0.30 };
    // Long labels (Del, Esc, AltGr) fit in the key.
    let fit = key_w * 0.82 / (n.max(1) as f32 * 0.62);
    base.min(fit.max(key_h * 0.2))
}

/// Background: rounded top corners, top hairline. The pixmap is cleared first.
fn draw_background(pm: &mut Pixmap, theme: &Theme, scale: f32) {
    pm.fill(Color::TRANSPARENT);
    let (w, h) = (pm.width() as f32, pm.height() as f32);
    let radius = 18.0 * scale;
    if let Some(bg) = round_rect(
        KeyRect {
            x: 0.0,
            y: 0.0,
            w,
            h: h + radius,
        },
        radius,
    ) {
        pm.fill_path(
            &bg,
            &paint(theme.bg),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
        let stroke = Stroke {
            width: scale,
            ..Stroke::default()
        };
        pm.stroke_path(
            &bg,
            &paint(theme.line),
            &stroke,
            Transform::identity(),
            None,
        );
    }
}

fn draw_key(pm: &mut Pixmap, painter: &mut Painter, theme: &Theme, v: &KeyView, scale: f32) {
    let xf = Transform::from_scale(scale, scale);
    let r = v.rect;
    let fill = if v.pressed {
        theme.key_pressed
    } else if v.locked {
        theme.accent
    } else if v.active {
        with_alpha(theme.accent, 0.35)
    } else {
        match v.look {
            Look::Normal => theme.key,
            Look::Special => theme.key_special,
            Look::Accent => with_alpha(theme.accent, 0.85),
        }
    };
    let radius = (r.h.min(r.w) * 0.22).max(4.0);
    if let Some(p) = round_rect(r, radius) {
        pm.fill_path(&p, &paint(fill), FillRule::Winding, xf, None);
        if v.active && !v.locked {
            let stroke = Stroke {
                width: 2.0,
                ..Stroke::default()
            };
            pm.stroke_path(&p, &paint(theme.accent), &stroke, xf, None);
        } else if !v.pressed {
            let stroke = Stroke {
                width: 1.0,
                ..Stroke::default()
            };
            pm.stroke_path(&p, &paint(theme.line), &stroke, xf, None);
        }
    }
    let ink = if v.locked || (v.look == Look::Accent && !v.pressed) {
        theme.on_accent
    } else {
        theme.ink
    };
    let (cx, cy) = r.center();
    let size = font_size(&v.label, r.h, r.w);
    let bold = v.look != Look::Normal || v.label.chars().count() > 1;
    painter.text_centered(
        pm,
        &v.label,
        cx * scale,
        cy * scale,
        size * scale,
        ink,
        bold,
    );
    if let Some(hint) = &v.hint {
        let hs = r.h * 0.2;
        painter.text_centered(
            pm,
            hint,
            (r.x + r.w - hs * 0.9) * scale,
            (r.y + hs) * scale,
            hs * scale,
            theme.dim,
            false,
        );
    }
}

/// Draws the whole keyboard into `pm` (physical pixels; `scale` = logical -> physical scale).
pub fn draw(pm: &mut Pixmap, painter: &mut Painter, theme: &Theme, views: &[KeyView], scale: f32) {
    draw_background(pm, theme, scale);
    for v in views {
        draw_key(pm, painter, theme, v, scale);
    }
}

/// Redraws only the keys `which` (press, release, modifier): the background under each key is restored, then the key is redrawn.
/// Returns the changed rectangle `(x, y, width, height)` in physical pixels.
pub fn redraw_keys(
    pm: &mut Pixmap,
    painter: &mut Painter,
    theme: &Theme,
    views: &[KeyView],
    which: &[usize],
    scale: f32,
) -> Option<(i32, i32, i32, i32)> {
    let (pw, ph) = (pm.width() as i32, pm.height() as i32);
    let bg = theme.bg.premultiply().to_color_u8();
    let mut dirty: Option<(i32, i32, i32, i32)> = None;
    for &i in which {
        let Some(v) = views.get(i) else {
            continue;
        };
        let m = 3.0; // margin: outline and edge smoothing
        let x0 = (((v.rect.x - m) * scale).floor() as i32).clamp(0, pw);
        let y0 = (((v.rect.y - m) * scale).floor() as i32).clamp(0, ph);
        let x1 = (((v.rect.x + v.rect.w + m) * scale).ceil() as i32).clamp(0, pw);
        let y1 = (((v.rect.y + v.rect.h + m) * scale).ceil() as i32).clamp(0, ph);
        let px = pm.pixels_mut();
        for y in y0..y1 {
            px[(y * pw + x0) as usize..(y * pw + x1) as usize].fill(bg);
        }
        draw_key(pm, painter, theme, v, scale);
        dirty = Some(match dirty {
            None => (x0, y0, x1, y1),
            Some((a, b, c, d)) => (a.min(x0), b.min(y0), c.max(x1), d.max(y1)),
        });
    }
    dirty.map(|(a, b, c, d)| (a, b, c - a, d - b))
}

fn with_alpha(c: Color, a: f32) -> Color {
    Color::from_rgba(c.red(), c.green(), c.blue(), a).unwrap_or(c)
}

pub fn new_pixmap(w: u32, h: u32) -> Option<Pixmap> {
    Pixmap::new(w.max(1), h.max(1))
}

pub fn save_png(pm: &Pixmap, path: &std::path::Path) -> Result<(), String> {
    pm.save_png(path).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::layout::{rows, Page};

    #[test]
    fn keys_stay_inside_the_surface_and_do_not_overlap() {
        for page in [
            Page::Letters,
            Page::Symbols,
            Page::Symbols2,
            Page::Numpad,
            Page::Fn,
            Page::Emoji,
        ] {
            let r = rows(page);
            for (w, h) in [(1920.0, 400.0), (1200.0, 520.0), (800.0, 300.0)] {
                let rects = compute(&r, w, h);
                let n: usize = r.iter().map(Vec::len).sum();
                assert_eq!(rects.len(), n);
                for k in &rects {
                    assert!(k.x >= 0.0 && k.x + k.w <= w + 0.5, "{page:?} {w}");
                    assert!(k.y >= 0.0 && k.y + k.h <= h + 0.5, "{page:?} {h}");
                }
                for (i, a) in rects.iter().enumerate() {
                    for b in &rects[i + 1..] {
                        let ox = a.x < b.x + b.w - 0.01 && b.x < a.x + a.w - 0.01;
                        let oy = a.y < b.y + b.h - 0.01 && b.y < a.y + a.h - 0.01;
                        assert!(!(ox && oy), "{page:?} overlap");
                    }
                }
            }
        }
    }

    #[test]
    fn touch_targets_are_large_enough_on_a_tablet() {
        // 1920x1080, keyboard ~38 % of the height: targets >= 48 px.
        let rects = compute(&rows(Page::Letters), 1920.0, 410.0);
        for k in &rects {
            assert!(k.h >= 48.0 && k.w >= 48.0, "{k:?}");
        }
    }

    #[test]
    fn numpad_is_not_stretched_across_the_screen() {
        let rects = compute(&rows(Page::Numpad), 1920.0, 410.0);
        let max_x = rects.iter().map(|k| k.x + k.w).fold(0.0, f32::max);
        let min_x = rects.iter().map(|k| k.x).fold(f32::MAX, f32::min);
        assert!(max_x - min_x < 1920.0 * 0.6);
    }

    #[test]
    fn hit_prefers_containing_key_then_nearest_in_gap() {
        let rects = compute(&rows(Page::Letters), 1920.0, 410.0);
        let c = rects[3].center();
        assert_eq!(hit(&rects, c.0, c.1, 8.0), Some(3));
        let gap_x = (rects[3].x + rects[3].w + rects[4].x) / 2.0;
        let i = hit(&rects, gap_x, c.1, 8.0).unwrap();
        assert!(i == 3 || i == 4);
        assert_eq!(hit(&rects, -50.0, -50.0, 8.0), None);
    }

    #[test]
    fn draws_without_panicking() {
        let r = rows(Page::Letters);
        let rects = compute(&r, 800.0, 300.0);
        let views: Vec<KeyView> = rects
            .into_iter()
            .map(|rect| KeyView {
                rect,
                label: "\u{e9}".into(),
                hint: Some("2".into()),
                look: Look::Normal,
                pressed: false,
                active: false,
                locked: false,
            })
            .collect();
        let mut pm = new_pixmap(800, 300).unwrap();
        let mut painter = Painter::new();
        draw(
            &mut pm,
            &mut painter,
            &Theme::from_key("dark", true, 1.0),
            &views,
            1.0,
        );
        assert!(pm.data().iter().any(|b| *b != 0));
    }
}
