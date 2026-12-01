//! Widget base and factory.

use std::sync::Arc;

use serde_json::{Map, Value};
use tiny_skia::Pixmap;

use crate::audio::AudioEngine;
use crate::mpris::Mpris;
use crate::render::{self};
use crate::sysinfo::SysStats;
use crate::text::{Align, TextEngine};
use crate::theme::{hex_rgb, Rgb, Style};

mod clock;
mod gauges;
mod notes;
mod nowplaying;
mod spectrum;
mod wave;
mod weather;

#[derive(Clone)]
pub struct Shared {
    pub audio: Arc<AudioEngine>,
    pub stats: Arc<SysStats>,
    pub mpris: Arc<Mpris>,
}

impl Shared {
    pub fn new() -> Self {
        Shared {
            audio: AudioEngine::new(),
            stats: SysStats::new(),
            mpris: Mpris::new(),
        }
    }
}

pub struct DrawCtx<'a> {
    pub text: &'a mut TextEngine,
    #[allow(dead_code)]
    pub frame: u64,
}

/// Surface rectangle actually modified (pixel coordinates). `None` means
/// "the whole surface". Used for partial Wayland `damage_buffer` and to limit
/// the copy to the `wl_shm` buffer.
pub type Damage = Option<(u32, u32, u32, u32)>;

pub trait Widget {
    fn refresh_hz(&self) -> u32;
    fn interactive(&self) -> bool {
        false
    }
    fn incremental(&self) -> bool {
        false
    }
    fn dirty(&mut self) -> bool {
        true
    }
    fn draw(&mut self, pm: &mut Pixmap, w: u32, h: u32, ctx: &mut DrawCtx) -> Damage;
    fn teardown(&mut self) {}

    fn key(&mut self, _keysym: u32, _utf8: Option<&str>) -> bool {
        false
    }
    fn pointer(&mut self, _x: f64, _y: f64, _pressed: bool) -> bool {
        false
    }
    fn set_focus(&mut self, _focused: bool) {}
}

pub struct Base {
    pub style: Style,
    pub cfg: WCfg,
}

#[derive(Clone, Default)]
pub struct WCfg(pub Map<String, Value>);

impl WCfg {
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self.0.get(key) {
            Some(Value::Null) => None,
            other => other,
        }
    }
    pub fn str(&self, key: &str, fallback: &str) -> String {
        match self.get(key) {
            Some(Value::String(s)) => s.clone(),
            _ => fallback.to_string(),
        }
    }
    pub fn opt_str(&self, key: &str) -> Option<String> {
        match self.get(key) {
            Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
            _ => None,
        }
    }
    pub fn f32(&self, key: &str, fallback: f32) -> f32 {
        crate::config::as_f64(self.get(key))
            .map(|v| v as f32)
            .unwrap_or(fallback)
    }
    pub fn i64(&self, key: &str, fallback: i64) -> i64 {
        crate::config::as_f64(self.get(key))
            .map(|v| v as i64)
            .unwrap_or(fallback)
    }
    pub fn bool(&self, key: &str, fallback: bool) -> bool {
        match self.get(key) {
            Some(Value::Bool(b)) => *b,
            _ => fallback,
        }
    }
    pub fn list(&self, key: &str) -> Vec<String> {
        match self.get(key) {
            Some(Value::Array(a)) => a
                .iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect(),
            _ => Vec::new(),
        }
    }
}

impl Base {
    fn new(wcfg: &Map<String, Value>, appearance: &Map<String, Value>) -> Self {
        Base {
            style: Style::new(Some(appearance), Some(wcfg)),
            cfg: WCfg(wcfg.clone()),
        }
    }

    fn alpha(&self) -> f32 {
        self.cfg.f32("opacity", 1.0).clamp(0.0, 1.0)
    }

    fn shadow(&self) -> String {
        self.style.get_str("shadow_mode", "soft")
    }

    fn scale(&self) -> f32 {
        self.style.scale()
    }

    fn pad(&self) -> f32 {
        self.style.content_pad()
    }

    fn ink_or(&self, level: u8, override_key: &str) -> Rgb {
        match self.cfg.opt_str(override_key) {
            Some(s) => hex_rgb(Some(&Value::String(s)), self.style.ink(level)),
            None => self.style.ink(level),
        }
    }

    fn ink(&self, level: u8) -> Rgb {
        self.style.ink(level)
    }

    fn c1(&self) -> Rgb {
        match self.cfg.opt_str("color1") {
            Some(s) => hex_rgb(Some(&Value::String(s)), self.style.accent1()),
            None => self.style.accent1(),
        }
    }

    fn c2(&self) -> Rgb {
        match self.cfg.opt_str("color2") {
            Some(s) => hex_rgb(Some(&Value::String(s)), self.style.accent2()),
            None => self.style.accent2(),
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn text(
        &self,
        ctx: &mut DrawCtx,
        pm: &mut Pixmap,
        txt: &str,
        x: f32,
        y: f32,
        role: &str,
        size: Option<f32>,
        color: Rgb,
        align: Align,
        alpha: f32,
        numeric: bool,
        max_width: Option<f32>,
    ) -> (f32, f32) {
        let spec = self.style.role(role, size);
        let shadow = self.shadow();
        ctx.text.draw(
            pm, txt, x, y, &spec, color, align, alpha, numeric, max_width, &shadow,
        )
    }

    fn measure(
        &self,
        ctx: &mut DrawCtx,
        txt: &str,
        role: &str,
        size: Option<f32>,
        numeric: bool,
    ) -> (f32, f32) {
        let spec = self.style.role(role, size);
        ctx.text.measure(txt, &spec, numeric, None)
    }

    fn scrim(&self, pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32) {
        render::draw_scrim(pm, &self.style, x, y, w, h);
    }

    fn scrim_around(&self, pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32) {
        render::scrim_around(pm, &self.style, x, y, w, h);
    }
}

pub fn build(
    name: &str,
    wcfg: &Map<String, Value>,
    appearance: &Map<String, Value>,
    shared: &Shared,
) -> Option<Box<dyn Widget>> {
    let base = Base::new(wcfg, appearance);
    match name {
        crate::config::CLOCK => Some(Box::new(clock::Clock::new(base))),
        crate::config::GAUGES => Some(Box::new(gauges::Gauges::new(base, shared))),
        crate::config::SPECTRUM => Some(Box::new(spectrum::Spectrum::new(base, shared))),
        crate::config::NOWPLAYING => Some(Box::new(nowplaying::NowPlaying::new(base, shared))),
        crate::config::WEATHER => Some(Box::new(weather::Weather::new(base))),
        crate::config::NOTES => Some(Box::new(notes::Notes::new(base))),
        _ => None,
    }
}
