use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::Value;
use tiny_skia::{Paint, PathBuilder, Pixmap, Stroke, Transform};

use super::{Base, Damage, DrawCtx, Widget};
use crate::render::sk;
use crate::text::Align;
use crate::theme::Rgb;

const API: &str = "https://api.open-meteo.com/v1/forecast";

fn wmo(code: i64) -> (&'static str, &'static str) {
    match code {
        0 => ("clear", "clear sky"),
        1 => ("partly", "mostly clear"),
        2 => ("partly", "partly cloudy"),
        3 => ("cloudy", "overcast"),
        45 => ("fog", "fog"),
        48 => ("fog", "freezing fog"),
        51 => ("drizzle", "light drizzle"),
        53 => ("drizzle", "drizzle"),
        55 => ("drizzle", "heavy drizzle"),
        56 | 57 => ("drizzle", "freezing drizzle"),
        61 => ("rain", "light rain"),
        63 => ("rain", "rain"),
        65 => ("rain", "heavy rain"),
        66 | 67 => ("rain", "freezing rain"),
        71 => ("snow", "light snow"),
        73 => ("snow", "snow"),
        75 => ("snow", "heavy snow"),
        77 => ("snow", "snow grains"),
        80 | 81 => ("rain", "showers"),
        82 => ("storm", "heavy showers"),
        85 | 86 => ("snow", "snow showers"),
        95 => ("storm", "thunderstorm"),
        96 | 99 => ("storm", "thunderstorm with hail"),
        _ => ("cloudy", ""),
    }
}

fn emoji(kind: &str) -> &'static str {
    match kind {
        "clear" => "\u{2600}",
        "partly" => "\u{26C5}",
        "cloudy" => "\u{2601}",
        "fog" => "\u{1F32B}",
        "drizzle" => "\u{1F326}",
        "rain" => "\u{1F327}",
        "snow" => "\u{1F328}",
        "storm" => "\u{26C8}",
        _ => "\u{2022}",
    }
}

#[derive(Default)]
struct Fetch {
    data: Option<Value>,
    error: String,
}

pub struct Weather {
    base: Base,
    shared: Arc<Mutex<Fetch>>,
    busy: Arc<AtomicBool>,
    next_fetch: Instant,
    last_tok: (bool, i64),
}

impl Weather {
    pub fn new(base: Base) -> Self {
        let lat = base.cfg.f32("lat", 48.8566);
        let lon = base.cfg.f32("lon", 2.3522);
        let mut fetch = Fetch::default();
        if let Some(v) = read_cache(lat, lon) {
            fetch.data = Some(v);
        }
        Weather {
            base,
            shared: Arc::new(Mutex::new(fetch)),
            busy: Arc::new(AtomicBool::new(false)),
            next_fetch: Instant::now(),
            last_tok: (false, i64::MIN),
        }
    }

    fn maybe_fetch(&mut self) {
        if self.busy.load(Ordering::Relaxed) || Instant::now() < self.next_fetch {
            return;
        }
        let minutes = self.base.cfg.f32("refresh_minutes", 15.0).max(5.0);
        self.next_fetch = Instant::now() + Duration::from_secs_f32(minutes * 60.0);
        self.busy.store(true, Ordering::Relaxed);

        let lat = self.base.cfg.f32("lat", 48.8566);
        let lon = self.base.cfg.f32("lon", 2.3522);
        let units = self.base.cfg.str("units", "celsius");
        let shared = Arc::clone(&self.shared);
        let busy = Arc::clone(&self.busy);
        std::thread::Builder::new()
            .name("cw-weather".into())
            .spawn(move || {
                match fetch_forecast(lat, lon, &units) {
                    Ok(v) => {
                        write_cache(lat, lon, &v);
                        if let Ok(mut g) = shared.lock() {
                            g.data = Some(v);
                            g.error.clear();
                        }
                    }
                    Err(e) => {
                        if let Ok(mut g) = shared.lock() {
                            g.error = e;
                        }
                    }
                }
                busy.store(false, Ordering::Relaxed);
            })
            .ok();
    }
}

impl Widget for Weather {
    fn refresh_hz(&self) -> u32 {
        1
    }

    fn dirty(&mut self) -> bool {
        self.maybe_fetch();
        let g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        let temp = g
            .data
            .as_ref()
            .and_then(|d| d.pointer("/current/temperature_2m"))
            .and_then(|v| v.as_f64())
            .map(|t| (t * 10.0) as i64)
            .unwrap_or(i64::MIN);
        let tok = (g.data.is_some(), temp);
        if tok != self.last_tok {
            self.last_tok = tok;
            true
        } else {
            false
        }
    }

    fn draw(&mut self, pm: &mut Pixmap, w: u32, h: u32, ctx: &mut DrawCtx) -> Damage {
        self.maybe_fetch();
        let (wf, hf) = (w as f32, h as f32);
        let b = &self.base;
        let alpha = b.alpha();
        let pad = b.pad();
        let unit = if b.cfg.str("units", "celsius") == "celsius" {
            "\u{00B0}C"
        } else {
            "\u{00B0}F"
        };

        let g = self.shared.lock().unwrap_or_else(|e| e.into_inner());
        let Some(data) = g.data.clone() else {
            let msg = if g.error.is_empty() {
                "Loading\u{2026}"
            } else {
                "Weather unavailable"
            };
            drop(g);
            let (tw, th) = b.measure(ctx, msg, "body", None, false);
            b.scrim_around(pm, (wf - tw) / 2.0, (hf - th) / 2.0, tw, th);
            b.text(
                ctx,
                pm,
                msg,
                wf / 2.0,
                (hf - th) / 2.0,
                "body",
                None,
                b.ink(3),
                Align::Center,
                alpha,
                false,
                None,
            );
            return None;
        };
        drop(g);

        b.scrim(pm, 0.0, 0.0, wf, hf);

        let cur = data.get("current").cloned().unwrap_or(Value::Null);
        let temp = cur.get("temperature_2m").and_then(|v| v.as_f64());
        let felt = cur.get("apparent_temperature").and_then(|v| v.as_f64());
        let code = cur
            .get("weather_code")
            .and_then(|v| v.as_i64())
            .unwrap_or(0);
        let (kind, label) = wmo(code);

        let daily = data.get("daily").cloned().unwrap_or(Value::Null);
        let tmax = daily
            .pointer("/temperature_2m_max/0")
            .and_then(|v| v.as_f64());
        let tmin = daily
            .pointer("/temperature_2m_min/0")
            .and_then(|v| v.as_f64());

        let hero = b.cfg.f32("hero_size", 48.0) * b.scale();
        let icon_style = b.cfg.str("icon_style", "vector");
        let mut x = pad;

        if icon_style == "vector" {
            let s = hero * 1.05;
            draw_icon(pm, kind, x + s / 2.0, hf * 0.40, s, b.c1(), alpha);
            x += s + 14.0;
        } else if icon_style == "emoji" {
            let (ew, _) = b.measure(ctx, emoji(kind), "hero", Some(hero), false);
            b.text(
                ctx,
                pm,
                emoji(kind),
                x,
                hf * 0.14,
                "hero",
                Some(hero),
                b.ink(1),
                Align::Left,
                alpha,
                false,
                None,
            );
            x += ew + 14.0;
        }

        let temp_txt = temp
            .map(|t| format!("{t:.0}{unit}"))
            .unwrap_or_else(|| "\u{2014}".to_string());
        let (_, th) = b.text(
            ctx,
            pm,
            &temp_txt,
            x,
            hf * 0.16,
            "hero",
            Some(hero),
            b.ink_or(1, "color1"),
            Align::Left,
            alpha,
            true,
            None,
        );
        let mut label_s = label.to_string();
        if let Some(first) = label_s.get_mut(0..1) {
            first.make_ascii_uppercase();
        }
        b.text(
            ctx,
            pm,
            &label_s,
            x,
            hf * 0.16 + th - hero * 0.06,
            "body",
            None,
            b.ink(2),
            Align::Left,
            alpha,
            false,
            Some(wf - x - pad),
        );

        let mut bits: Vec<String> = Vec::new();
        let city = b.cfg.str("city", "");
        if !city.is_empty() {
            bits.push(city);
        }
        if b.cfg.bool("show_minmax", true) {
            if let (Some(mx), Some(mn)) = (tmax, tmin) {
                bits.push(format!("{mx:.0}\u{00B0} / {mn:.0}\u{00B0}"));
            }
        }
        if b.cfg.bool("show_feels_like", false) {
            if let Some(f) = felt {
                bits.push(format!("feels like {f:.0}\u{00B0}"));
            }
        }
        b.text(
            ctx,
            pm,
            &bits.join("  \u{00B7}  "),
            pad,
            hf - pad - 4.0,
            "caption",
            None,
            b.ink(3),
            Align::Left,
            alpha,
            false,
            Some(wf - 2.0 * pad),
        );
        None
    }
}

fn fetch_forecast(lat: f32, lon: f32, units: &str) -> Result<Value, String> {
    let url = format!(
        "{API}?latitude={lat}&longitude={lon}\
         &current=temperature_2m,weather_code,apparent_temperature\
         &daily=temperature_2m_max,temperature_2m_min\
         &timezone=auto&forecast_days=1&temperature_unit={units}"
    );
    let body = ureq::get(&url)
        .header("User-Agent", "cosmic-widgets")
        .call()
        .map_err(|e| e.to_string())?
        .body_mut()
        .with_config()
        .limit(1_000_000)
        .read_to_string()
        .map_err(|e| e.to_string())?;
    serde_json::from_str(&body).map_err(|e| e.to_string())
}

fn cache_path(lat: f32, lon: f32) -> std::path::PathBuf {
    common::xdg::cache_home()
        .join("cosmic-widgets")
        .join(format!("weather-{lat:.4}-{lon:.4}.json"))
}

fn read_cache(lat: f32, lon: f32) -> Option<Value> {
    let bytes = std::fs::read(cache_path(lat, lon)).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn write_cache(lat: f32, lon: f32, v: &Value) {
    let p = cache_path(lat, lon);
    if let Some(parent) = p.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    let _ = common::config::save_atomic(&p, v);
}

fn stroke(pm: &mut Pixmap, path: &tiny_skia::Path, col: Rgb, a: f32, width: f32) {
    let mut paint = Paint::default();
    paint.set_color(sk(col, a));
    paint.anti_alias = true;
    let s = Stroke {
        width,
        line_cap: tiny_skia::LineCap::Round,
        ..Stroke::default()
    };
    pm.stroke_path(path, &paint, &s, Transform::identity(), None);
}

fn fill(pm: &mut Pixmap, path: &tiny_skia::Path, col: Rgb, a: f32) {
    let mut paint = Paint::default();
    paint.set_color(sk(col, a));
    paint.anti_alias = true;
    pm.fill_path(
        path,
        &paint,
        tiny_skia::FillRule::Winding,
        Transform::identity(),
        None,
    );
}

fn cloud(pm: &mut Pixmap, cx: f32, cy: f32, s: f32, col: Rgb, a: f32) {
    let mut pb = PathBuilder::new();
    for (dx, dy, r) in [(-0.26, 0.02, 0.24), (0.02, -0.14, 0.30), (0.28, 0.04, 0.22)] {
        pb.push_circle(cx + dx * s, cy + dy * s, r * s);
    }
    if let Some(rect) = tiny_skia::Rect::from_xywh(cx - 0.30 * s, cy - 0.02 * s, 0.60 * s, 0.28 * s)
    {
        pb.push_rect(rect);
    }
    if let Some(p) = pb.finish() {
        fill(pm, &p, col, a);
    }
}

fn sun(pm: &mut Pixmap, cx: f32, cy: f32, s: f32, col: Rgb, a: f32, rays: bool) {
    if let Some(p) = PathBuilder::from_circle(cx, cy, 0.26 * s) {
        fill(pm, &p, col, a);
    }
    if rays {
        for i in 0..8 {
            let ang = i as f32 * std::f32::consts::FRAC_PI_4;
            let mut pb = PathBuilder::new();
            pb.move_to(cx + ang.cos() * 0.36 * s, cy + ang.sin() * 0.36 * s);
            pb.line_to(cx + ang.cos() * 0.48 * s, cy + ang.sin() * 0.48 * s);
            if let Some(p) = pb.finish() {
                stroke(pm, &p, col, a, (0.055 * s).max(1.5));
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn streaks(
    pm: &mut Pixmap,
    cx: f32,
    cy: f32,
    s: f32,
    col: Rgb,
    a: f32,
    n: i32,
    length: f32,
    width: f32,
) {
    for i in 0..n {
        let x = cx + (i as f32 - (n as f32 - 1.0) / 2.0) * 0.22 * s;
        let mut pb = PathBuilder::new();
        pb.move_to(x + 0.10 * s, cy);
        pb.line_to(x - 0.10 * s, cy + length * s);
        if let Some(p) = pb.finish() {
            stroke(pm, &p, col, a, (width * s).max(1.4));
        }
    }
}

fn draw_icon(pm: &mut Pixmap, kind: &str, cx: f32, cy: f32, s: f32, col: Rgb, a: f32) {
    match kind {
        "clear" => sun(pm, cx, cy, s, col, a, true),
        "partly" => {
            sun(pm, cx + 0.16 * s, cy - 0.20 * s, s * 0.72, col, a, true);
            cloud(pm, cx - 0.04 * s, cy + 0.10 * s, s * 0.92, col, a);
        }
        "cloudy" => cloud(pm, cx, cy, s, col, a),
        "fog" => {
            cloud(pm, cx, cy - 0.10 * s, s * 0.9, col, a * 0.85);
            for i in 0..3 {
                let y = cy + (0.22 + i as f32 * 0.13) * s;
                let mut pb = PathBuilder::new();
                pb.move_to(cx - (0.30 - i as f32 * 0.04) * s, y);
                pb.line_to(cx + (0.30 - i as f32 * 0.04) * s, y);
                if let Some(p) = pb.finish() {
                    stroke(pm, &p, col, a, (0.05 * s).max(1.4));
                }
            }
        }
        _ => {
            cloud(pm, cx, cy - 0.12 * s, s * 0.92, col, a);
            let base = cy + 0.24 * s;
            match kind {
                "drizzle" => streaks(pm, cx, base, s, col, a * 0.8, 3, 0.13, 0.04),
                "rain" => streaks(pm, cx, base, s, col, a, 3, 0.20, 0.05),
                "snow" => {
                    for i in 0..3 {
                        if let Some(p) = PathBuilder::from_circle(
                            cx + (i as f32 - 1.0) * 0.22 * s,
                            base + 0.10 * s,
                            0.05 * s,
                        ) {
                            fill(pm, &p, col, a);
                        }
                    }
                }
                "storm" => {
                    let mut pb = PathBuilder::new();
                    pb.move_to(cx + 0.06 * s, base - 0.02 * s);
                    pb.line_to(cx - 0.10 * s, base + 0.20 * s);
                    pb.line_to(cx + 0.01 * s, base + 0.20 * s);
                    pb.line_to(cx - 0.05 * s, base + 0.40 * s);
                    pb.line_to(cx + 0.16 * s, base + 0.14 * s);
                    pb.line_to(cx + 0.04 * s, base + 0.14 * s);
                    pb.close();
                    if let Some(p) = pb.finish() {
                        fill(pm, &p, col, a);
                    }
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wmo_maps_known_codes() {
        assert_eq!(wmo(0), ("clear", "clear sky"));
        assert_eq!(wmo(3).0, "cloudy");
        assert_eq!(wmo(95).0, "storm");
        assert_eq!(wmo(61).0, "rain");
        assert_eq!(wmo(1234).0, "cloudy");
    }
}
