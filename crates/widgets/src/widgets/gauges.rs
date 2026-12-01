use std::collections::HashMap;

use tiny_skia::Pixmap;

use super::{Base, Damage, DrawCtx, Shared, Widget};
use crate::render::{sk, stroke_arc, stroke_circle};
use crate::sysinfo::{Readings, SysStats};
use crate::text::Align;
use crate::theme::Rgb;
use std::sync::Arc;

const KEYS: [&str; 4] = ["cpu", "ram", "gpu", "net"];

fn label(key: &str) -> &'static str {
    match key {
        "cpu" => "CPU",
        "ram" => "RAM",
        "gpu" => "GPU",
        _ => "NET",
    }
}

pub struct Gauges {
    base: Base,
    stats: Arc<SysStats>,
    shown: HashMap<String, f32>,
    last_token: (i32, i32, i32, i32, bool),
    settle_until: std::time::Instant,
}

struct Reading {
    frac: f32,
    value: String,
    unit: &'static str,
    pct: Option<f32>,
}

impl Gauges {
    pub fn new(base: Base, shared: &Shared) -> Self {
        shared.stats.acquire();
        Gauges {
            base,
            stats: Arc::clone(&shared.stats),
            shown: HashMap::new(),
            last_token: (-1, -1, -1, -1, false),
            settle_until: std::time::Instant::now(),
        }
    }

    fn smooth(&mut self, key: &str, target: f32) -> f32 {
        let cur = self.shown.get(key).copied().unwrap_or(0.0);
        let next = cur + (target - cur) * 0.18;
        self.shown.insert(key.to_string(), next);
        next
    }

    fn readings(&self, r: &Readings) -> HashMap<&'static str, Reading> {
        let dec = self.base.cfg.i64("decimals", 0).clamp(0, 3) as usize;
        let scale_val = self.base.cfg.get("net_scale").cloned();
        let full = match scale_val {
            Some(serde_json::Value::String(s)) if s == "auto" => r.net_peak.max(1.0),
            other => crate::config::as_f64(other.as_ref())
                .map(|v| v as f32)
                .unwrap_or(12.0)
                .max(0.1),
        };
        let net = r.rx + r.tx;
        let mut m = HashMap::new();
        m.insert(
            "cpu",
            Reading {
                frac: r.cpu / 100.0,
                value: format!("{:.*}", dec, r.cpu),
                unit: "%",
                pct: Some(r.cpu),
            },
        );
        m.insert(
            "ram",
            Reading {
                frac: r.ram / 100.0,
                value: format!("{:.*}", dec, r.ram),
                unit: "%",
                pct: Some(r.ram),
            },
        );
        m.insert(
            "gpu",
            Reading {
                frac: r.gpu / 100.0,
                value: format!("{:.*}", dec, r.gpu),
                unit: "%",
                pct: Some(r.gpu),
            },
        );
        m.insert(
            "net",
            Reading {
                frac: (net / full).min(1.0),
                value: format!("{net:.1}"),
                unit: "Mo/s",
                pct: None,
            },
        );
        m
    }

    fn status(&self, pct: Option<f32>) -> Option<(&'static str, Rgb)> {
        let pct = pct?;
        if !self.base.cfg.bool("status_colors", true) {
            return None;
        }
        let warn = self.base.cfg.f32("warn_at", 75.0);
        let crit = self.base.cfg.f32("crit_at", 90.0);
        if pct >= crit {
            Some(("critical", self.base.style.status("critical")))
        } else if pct >= warn {
            Some(("warning", self.base.style.status("warning")))
        } else {
            None
        }
    }
}

impl Widget for Gauges {
    fn refresh_hz(&self) -> u32 {
        6
    }

    fn teardown(&mut self) {
        self.stats.release();
    }

    fn dirty(&mut self) -> bool {
        let r = self.stats.snapshot();
        let tok = (
            (r.cpu / 3.0) as i32,
            (r.ram / 2.0) as i32,
            (r.gpu / 3.0) as i32,
            ((r.rx + r.tx) * 2.0) as i32,
            r.has_gpu,
        );
        if tok != self.last_token {
            self.last_token = tok;
            self.settle_until = std::time::Instant::now() + std::time::Duration::from_millis(1200);
        }
        std::time::Instant::now() < self.settle_until
    }

    fn draw(&mut self, pm: &mut Pixmap, w: u32, h: u32, ctx: &mut DrawCtx) -> Damage {
        let (w, h) = (w as f32, h as f32);
        let r = self.stats.snapshot();

        let show: Vec<String> = self
            .base
            .cfg
            .list("show")
            .into_iter()
            .filter(|s| KEYS.contains(&s.as_str()) && (s != "gpu" || r.has_gpu))
            .collect();
        let show: Vec<String> = if show.is_empty() && self.base.cfg.get("show").is_none() {
            KEYS.iter()
                .filter(|k| **k != "gpu" || r.has_gpu)
                .map(|s| s.to_string())
                .collect()
        } else {
            show
        };
        if show.is_empty() {
            return None;
        }

        self.base.scrim(pm, 0.0, 0.0, w, h);

        let data = self.readings(&r);
        let labels_on = self.base.cfg.bool("show_labels", true);
        let layout = self.base.cfg.str("layout", "row");
        let n = show.len();

        let (cols, rows) = match layout.as_str() {
            "column" => (1, n),
            "grid" => {
                let cols = if n > 1 { 2 } else { 1 };
                (cols, n.div_ceil(cols))
            }
            _ => (n, 1),
        };

        let pad = self.base.pad();
        let cell_w = (w - 2.0 * pad) / cols as f32;
        let cell_h = (h - 2.0 * pad) / rows as f32;
        let style = self.base.cfg.str("gauge_style", "ring");
        let (ca, cb) = (self.base.c1(), self.base.c2());

        for (i, key) in show.iter().enumerate() {
            let col_i = i % cols;
            let row_i = i / cols;
            let x0 = pad + col_i as f32 * cell_w;
            let y0 = pad + row_i as f32 * cell_h;
            let base_col = crate::render::mix(ca, cb, i as f32 / (n.max(2) - 1) as f32);
            let Some(reading) = data.get(key.as_str()) else {
                continue;
            };
            let frac = self.smooth(key, reading.frac.clamp(0.0, 1.0));
            let st = self.status(reading.pct);
            let col = st.map(|(_, c)| c).unwrap_or(base_col);
            let crit = st.map(|(n, _)| n == "critical").unwrap_or(false);

            if style == "bar" {
                self.draw_bar(
                    pm, ctx, key, reading, col, frac, x0, y0, cell_w, cell_h, labels_on,
                );
            } else {
                self.draw_ring(
                    pm,
                    ctx,
                    key,
                    reading,
                    col,
                    crit,
                    frac,
                    x0,
                    y0,
                    cell_w,
                    cell_h,
                    labels_on,
                    style == "arc",
                    &r,
                );
            }
        }
        None
    }
}

impl Gauges {
    #[allow(clippy::too_many_arguments)]
    fn draw_ring(
        &self,
        pm: &mut Pixmap,
        ctx: &mut DrawCtx,
        key: &str,
        reading: &Reading,
        col: Rgb,
        crit: bool,
        frac: f32,
        x0: f32,
        y0: f32,
        cw: f32,
        ch: f32,
        labels_on: bool,
        arc: bool,
        r: &Readings,
    ) {
        let b = &self.base;
        let alpha = b.alpha();
        let label_h = if labels_on { 16.0 * b.scale() } else { 0.0 };
        let label_y = y0 + ch - label_h;
        let radius = (cw * 0.36).min((label_y - y0 - 6.0) / 2.0).max(10.0);
        let cx = x0 + cw / 2.0;
        let cy = y0 + 4.0 + radius;
        let lw = (radius * b.cfg.f32("ring_thickness", 0.18) * 2.0).max(3.0);

        let (start, sweep) = if arc {
            let sweep = b.cfg.f32("arc_sweep", 300.0).to_radians();
            (
                std::f32::consts::FRAC_PI_2 + (std::f32::consts::TAU - sweep) / 2.0,
                sweep,
            )
        } else {
            (-std::f32::consts::FRAC_PI_2, std::f32::consts::TAU)
        };

        stroke_arc(
            pm,
            cx,
            cy,
            radius,
            start,
            start + sweep,
            lw,
            sk(col, 0.16 * alpha),
            false,
        );
        if frac > 0.002 {
            stroke_arc(
                pm,
                cx,
                cy,
                radius,
                start,
                start + sweep * frac,
                lw,
                sk(col, alpha),
                true,
            );
        }
        if crit {
            stroke_circle(
                pm,
                cx,
                cy,
                (radius - lw / 2.0 - 3.0).max(2.0),
                sk(col, 0.9 * alpha),
                2.0,
            );
        }

        let vsize = radius * 0.60;
        let usize_ = vsize * 0.55;
        let (vw, vh) = b.measure(ctx, &reading.value, "value", Some(vsize), true);
        let (uw, _) = b.measure(ctx, reading.unit, "value", Some(usize_), false);
        let vx = cx - (vw + uw * 1.08) / 2.0;
        let vy = cy - vh / 2.0;
        b.text(
            ctx,
            pm,
            &reading.value,
            vx,
            vy,
            "value",
            Some(vsize),
            b.ink(1),
            Align::Left,
            alpha,
            true,
            None,
        );
        b.text(
            ctx,
            pm,
            reading.unit,
            vx + vw + usize_ * 0.08,
            vy + vh - usize_ * 1.15,
            "value",
            Some(usize_),
            b.ink(3),
            Align::Left,
            alpha,
            false,
            None,
        );

        if labels_on {
            let mut txt = label(key).to_string();
            if key == "gpu" && b.cfg.bool("show_gpu_temp", true) && r.gpu_temp > 0.0 {
                txt = format!("{txt} {:.0}°", r.gpu_temp);
            }
            b.text(
                ctx,
                pm,
                &txt,
                cx,
                label_y,
                "label",
                None,
                b.ink(3),
                Align::Center,
                alpha,
                false,
                None,
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn draw_bar(
        &self,
        pm: &mut Pixmap,
        ctx: &mut DrawCtx,
        key: &str,
        reading: &Reading,
        col: Rgb,
        frac: f32,
        x0: f32,
        y0: f32,
        cw: f32,
        ch: f32,
        labels_on: bool,
    ) {
        let b = &self.base;
        let alpha = b.alpha();
        let inner = cw - 12.0;
        let bh = (ch * 0.22).clamp(4.0, 10.0);
        let by = y0 + ch * 0.55;

        if labels_on {
            b.text(
                ctx,
                pm,
                label(key),
                x0 + 6.0,
                y0 + 2.0,
                "label",
                None,
                b.ink(3),
                Align::Left,
                alpha,
                false,
                None,
            );
        }
        b.text(
            ctx,
            pm,
            &format!("{} {}", reading.value, reading.unit),
            x0 + inner + 6.0,
            y0,
            "body",
            None,
            b.ink(1),
            Align::Right,
            alpha,
            true,
            None,
        );

        crate::render::fill_round_rect(
            pm,
            x0 + 6.0,
            by,
            inner,
            bh,
            bh / 2.0,
            sk(col, 0.16 * alpha),
        );
        if frac > 0.002 {
            crate::render::fill_round_rect(
                pm,
                x0 + 6.0,
                by,
                (inner * frac).max(bh),
                bh,
                bh / 2.0,
                sk(col, alpha),
            );
        }
    }
}
