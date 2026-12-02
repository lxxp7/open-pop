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
            (0.5 + 0.28 * (x * 0.37 + phase).sin() + 0.2 * (x * 0.11 - phase).cos()).clamp(0.0, 1.0)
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
        let mut ctx = DrawCtx { text: &mut text };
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
    let mut ctx = DrawCtx { text: &mut text };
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
        let mut ctx = DrawCtx { text: &mut text };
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
