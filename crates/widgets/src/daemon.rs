//! Wayland-independent daemon logic: per-widget signature, layer-shell anchors.

use serde_json::{Map, Value};

use smithay_client_toolkit::shell::wlr_layer::{Anchor, Layer};

pub fn signature(name: &str, wcfg: &Value, glob: &Value, appearance: &Value) -> String {
    let mut clone = wcfg.clone();
    if name == crate::config::NOTES {
        if let Some(obj) = clone.as_object_mut() {
            obj.remove("text");
        }
    }
    serde_json::to_string(&Value::Array(vec![clone, glob.clone(), appearance.clone()]))
        .unwrap_or_default()
}

pub struct Geometry {
    pub width: u32,
    pub height: u32,
    pub anchor: Anchor,
    pub margin: (i32, i32, i32, i32),
}

pub fn geometry(wcfg: &Map<String, Value>) -> Geometry {
    let f = |k: &str, d: f64| -> f64 { crate::config::as_f64(wcfg.get(k)).unwrap_or(d) };
    let width = (f("width", 300.0) as i64).max(40) as u32;
    let height = (f("height", 150.0) as i64).max(40) as u32;
    let mx = f("margin_x", 0.0) as i32;
    let my = f("margin_y", 0.0) as i32;
    let pos = wcfg
        .get("position")
        .and_then(|v| v.as_str())
        .unwrap_or("center");

    let (mut anchor, mut top, mut right, mut bottom, mut left) = (Anchor::empty(), 0, 0, 0, 0);
    let mut set = |a: Anchor| anchor |= a;
    match pos {
        "top-left" => {
            set(Anchor::TOP);
            set(Anchor::LEFT);
            top = my;
            left = mx;
        }
        "top-center" => {
            set(Anchor::TOP);
            top = my;
        }
        "top-right" => {
            set(Anchor::TOP);
            set(Anchor::RIGHT);
            top = my;
            right = mx;
        }
        "middle-left" => {
            set(Anchor::LEFT);
            left = mx;
        }
        "middle-right" => {
            set(Anchor::RIGHT);
            right = mx;
        }
        "bottom-left" => {
            set(Anchor::BOTTOM);
            set(Anchor::LEFT);
            bottom = my;
            left = mx;
        }
        "bottom-center" => {
            set(Anchor::BOTTOM);
            bottom = my;
        }
        "bottom-right" => {
            set(Anchor::BOTTOM);
            set(Anchor::RIGHT);
            bottom = my;
            right = mx;
        }
        _ => {}
    }

    Geometry {
        width,
        height,
        anchor,
        margin: (top, right, bottom, left),
    }
}

pub fn layer_of(glob: &Value) -> Layer {
    match glob
        .get("layer")
        .and_then(|v| v.as_str())
        .unwrap_or("bottom")
    {
        "background" => Layer::Background,
        "top" => Layer::Top,
        _ => Layer::Bottom,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn geo(pos: &str, w: u64, h: u64, mx: i64, my: i64) -> Geometry {
        let v = json!({"position": pos, "width": w, "height": h, "margin_x": mx, "margin_y": my});
        geometry(v.as_object().unwrap())
    }

    #[test]
    fn nine_positions_match_v1_anchors() {
        let (t, b, l, r) = (Anchor::TOP, Anchor::BOTTOM, Anchor::LEFT, Anchor::RIGHT);
        let table = [
            ("top-left", t | l, (7, 0, 0, 5)),
            ("top-center", t, (7, 0, 0, 0)),
            ("top-right", t | r, (7, 5, 0, 0)),
            ("middle-left", l, (0, 0, 0, 5)),
            ("center", Anchor::empty(), (0, 0, 0, 0)),
            ("middle-right", r, (0, 5, 0, 0)),
            ("bottom-left", b | l, (0, 0, 7, 5)),
            ("bottom-center", b, (0, 0, 7, 0)),
            ("bottom-right", b | r, (0, 5, 7, 0)),
        ];
        for (pos, anchor, margin) in table {
            let g = geo(pos, 840, 860, 5, 7);
            assert_eq!(g.anchor, anchor, "{pos}");
            assert_eq!(g.margin, margin, "{pos}");
            assert_eq!((g.width, g.height), (840, 860), "{pos}");
        }
    }

    #[test]
    fn user_case_middle_right() {
        let g = geo("middle-right", 840, 860, 0, 0);
        assert_eq!(g.anchor, Anchor::RIGHT);
        assert_eq!(g.margin, (0, 0, 0, 0));
        assert_eq!((g.width, g.height), (840, 860));
    }

    #[test]
    fn size_is_floored_at_40() {
        let g = geo("center", 10, 3, 0, 0);
        assert_eq!((g.width, g.height), (40, 40));
    }
}
