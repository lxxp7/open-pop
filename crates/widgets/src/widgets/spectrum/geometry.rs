use tiny_skia::Pixmap;

pub fn resolve_orientation(cfg: &super::super::WCfg) -> Orient {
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
    pub(super) fn vertical(self) -> bool {
        matches!(self, Orient::Up | Orient::Down)
    }
}

#[inline]
#[cfg(test)]
pub(super) fn canon_to_px(orient: Orient, main: i32, cross: i32, w: i32, h: i32) -> (i32, i32) {
    match orient {
        Orient::Up => (main, h - 1 - cross),
        Orient::Down => (main, cross),
        Orient::Right => (cross, main),
        Orient::Left => (w - 1 - cross, main),
    }
}

pub(super) fn canon_rect(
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

pub(super) fn corner_radius(mode: &str, bw: f32, px: f32, scale: f32) -> f32 {
    match mode {
        "none" => 0.0,
        "full" => (bw / 2.0).min(px / 2.0),
        _ => (bw / 2.0).min(px).min(6.0 * scale),
    }
}

pub(super) fn clear_region(pm: &mut Pixmap, w: u32, rx: u32, ry: u32, rw: u32, rh: u32) {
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
pub(super) fn apply_edge_fade_region(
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
