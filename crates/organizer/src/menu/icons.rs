//! Menu icons, hand-drawn with Cairo.
//!
//! Why not `gtk::Image::from_icon_name`: any symbolic (SVG) icon loads librsvg
//! and the icon-theme caches, about 7 MB of RSS and ~6 ms on first paint
//! (measured) for a dozen strokes. Here each glyph is a path of a few segments
//! on an 18 x 18 grid, painted in the current text color (so light / dark themes
//! and the selected state apply by themselves). An unknown key draws nothing.

use gtk::cairo::Context;
use gtk::prelude::*;
use std::f64::consts::PI;

const GRID: f64 = 18.0;

#[cfg(test)]
pub const KEYS: &[&str] = &[
    "apps", "bolt", "camera", "sliders", "speaker", "plus", "trash", "refresh", "gear", "power",
    "search", "equal", "back", "next",
];

type Painter = fn(&Context);

fn painter(key: &str) -> Option<Painter> {
    Some(match key {
        "apps" => apps,
        "bolt" => bolt,
        "camera" => camera,
        "sliders" => sliders,
        "speaker" => speaker,
        "plus" => plus,
        "trash" => trash,
        "refresh" => refresh,
        "gear" => gear,
        "power" => power,
        "search" => search,
        "equal" => equal,
        "back" => back,
        "next" => next,
        _ => return None,
    })
}

#[cfg(test)]
pub fn known(key: &str) -> bool {
    painter(key).is_some()
}

/// Square drawing area of `px` pixels for glyph `key` (`None` if the key is
/// unknown). It takes the widget's CSS color (`color`).
pub fn widget(key: &str, px: i32) -> Option<gtk::DrawingArea> {
    let paint = painter(key)?;
    let area = gtk::DrawingArea::new();
    area.set_content_width(px);
    area.set_content_height(px);
    area.set_valign(gtk::Align::Center);
    area.set_halign(gtk::Align::Center);
    area.set_draw_func(move |a, cr, w, h| {
        let c = a.color();
        cr.set_source_rgba(
            f64::from(c.red()),
            f64::from(c.green()),
            f64::from(c.blue()),
            f64::from(c.alpha()),
        );
        cr.scale(f64::from(w) / GRID, f64::from(h) / GRID);
        cr.set_line_width(1.6);
        cr.set_line_cap(gtk::cairo::LineCap::Round);
        cr.set_line_join(gtk::cairo::LineJoin::Round);
        paint(cr);
    });
    Some(area)
}

fn line(cr: &Context, x1: f64, y1: f64, x2: f64, y2: f64) {
    cr.move_to(x1, y1);
    cr.line_to(x2, y2);
}

fn poly(cr: &Context, pts: &[(f64, f64)]) {
    for (i, (x, y)) in pts.iter().enumerate() {
        if i == 0 {
            cr.move_to(*x, *y);
        } else {
            cr.line_to(*x, *y);
        }
    }
}

fn rounded_rect(cr: &Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -PI / 2.0, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, PI / 2.0);
    cr.arc(x + r, y + h - r, r, PI / 2.0, PI);
    cr.arc(x + r, y + r, r, PI, 1.5 * PI);
    cr.close_path();
}

fn apps(cr: &Context) {
    for row in 0..3 {
        for col in 0..3 {
            cr.new_sub_path();
            cr.arc(
                3.5 + f64::from(col) * 5.5,
                3.5 + f64::from(row) * 5.5,
                1.5,
                0.0,
                2.0 * PI,
            );
        }
    }
    let _ = cr.fill();
}

fn bolt(cr: &Context) {
    poly(
        cr,
        &[
            (10.5, 1.5),
            (4.0, 10.0),
            (8.5, 10.0),
            (7.5, 16.5),
            (14.0, 7.5),
            (9.5, 7.5),
        ],
    );
    cr.close_path();
    let _ = cr.stroke();
}

fn camera(cr: &Context) {
    rounded_rect(cr, 2.0, 5.5, 14.0, 10.0, 2.0);
    let _ = cr.stroke();
    poly(cr, &[(6.0, 5.5), (7.0, 3.5), (11.0, 3.5), (12.0, 5.5)]);
    let _ = cr.stroke();
    cr.new_sub_path();
    cr.arc(9.0, 10.5, 2.6, 0.0, 2.0 * PI);
    let _ = cr.stroke();
}

fn sliders(cr: &Context) {
    line(cr, 2.0, 5.0, 4.0, 5.0);
    line(cr, 8.0, 5.0, 16.0, 5.0);
    line(cr, 2.0, 13.0, 10.0, 13.0);
    line(cr, 14.0, 13.0, 16.0, 13.0);
    let _ = cr.stroke();
    for (x, y) in [(6.0, 5.0), (12.0, 13.0)] {
        cr.new_sub_path();
        cr.arc(x, y, 2.0, 0.0, 2.0 * PI);
        let _ = cr.stroke();
    }
}

fn speaker(cr: &Context) {
    poly(
        cr,
        &[
            (2.5, 7.0),
            (5.5, 7.0),
            (9.0, 4.0),
            (9.0, 14.0),
            (5.5, 11.0),
            (2.5, 11.0),
        ],
    );
    cr.close_path();
    let _ = cr.stroke();
    for r in [4.0, 6.5] {
        cr.new_sub_path();
        cr.arc(9.0, 9.0, r, -PI / 4.0, PI / 4.0);
        let _ = cr.stroke();
    }
}

fn plus(cr: &Context) {
    cr.new_sub_path();
    cr.arc(9.0, 9.0, 7.0, 0.0, 2.0 * PI);
    let _ = cr.stroke();
    line(cr, 9.0, 5.5, 9.0, 12.5);
    line(cr, 5.5, 9.0, 12.5, 9.0);
    let _ = cr.stroke();
}

fn trash(cr: &Context) {
    line(cr, 3.0, 4.5, 15.0, 4.5);
    poly(cr, &[(7.0, 4.5), (7.0, 3.0), (11.0, 3.0), (11.0, 4.5)]);
    let _ = cr.stroke();
    poly(cr, &[(4.5, 4.5), (5.5, 15.5), (12.5, 15.5), (13.5, 4.5)]);
    let _ = cr.stroke();
    line(cr, 7.5, 7.5, 7.5, 13.0);
    line(cr, 10.5, 7.5, 10.5, 13.0);
    let _ = cr.stroke();
}

fn refresh(cr: &Context) {
    let (start, end) = (PI / 6.0, 5.0 * PI / 3.0);
    cr.new_sub_path();
    cr.arc(9.0, 9.0, 6.0, start, end);
    let _ = cr.stroke();
    // Arrowhead at the end of the arc: the stroke direction is the tangent.
    let (px, py) = (9.0 + 6.0 * end.cos(), 9.0 + 6.0 * end.sin());
    let (tx, ty) = (-end.sin(), end.cos());
    for sign in [-1.0f64, 1.0] {
        let a = 0.75 * sign;
        let (c, s) = (a.cos(), a.sin());
        let (dx, dy) = (tx * c - ty * s, tx * s + ty * c);
        line(cr, px, py, px - 3.6 * dx, py - 3.6 * dy);
    }
    let _ = cr.stroke();
}

fn gear(cr: &Context) {
    cr.new_sub_path();
    cr.arc(9.0, 9.0, 5.2, 0.0, 2.0 * PI);
    let _ = cr.stroke();
    cr.new_sub_path();
    cr.arc(9.0, 9.0, 1.9, 0.0, 2.0 * PI);
    let _ = cr.stroke();
    for i in 0..8 {
        let a = f64::from(i) * PI / 4.0;
        line(
            cr,
            9.0 + 5.2 * a.cos(),
            9.0 + 5.2 * a.sin(),
            9.0 + 7.6 * a.cos(),
            9.0 + 7.6 * a.sin(),
        );
    }
    let _ = cr.stroke();
}

fn power(cr: &Context) {
    cr.new_sub_path();
    cr.arc(9.0, 9.8, 6.0, -PI / 2.0 + 0.62, 1.5 * PI - 0.62);
    let _ = cr.stroke();
    line(cr, 9.0, 2.0, 9.0, 8.8);
    let _ = cr.stroke();
}

fn search(cr: &Context) {
    cr.new_sub_path();
    cr.arc(7.5, 7.5, 5.0, 0.0, 2.0 * PI);
    let _ = cr.stroke();
    line(cr, 11.2, 11.2, 15.5, 15.5);
    let _ = cr.stroke();
}

fn equal(cr: &Context) {
    line(cr, 3.5, 6.5, 14.5, 6.5);
    line(cr, 3.5, 11.5, 14.5, 11.5);
    let _ = cr.stroke();
}

fn back(cr: &Context) {
    poly(cr, &[(11.5, 3.5), (6.0, 9.0), (11.5, 14.5)]);
    let _ = cr.stroke();
}

fn next(cr: &Context) {
    poly(cr, &[(6.5, 3.5), (12.0, 9.0), (6.5, 14.5)]);
    let _ = cr.stroke();
}

#[cfg(test)]
mod tests {
    use super::*;
    use gtk::cairo::{Format, ImageSurface};

    #[test]
    fn every_glyph_paints_something_inside_its_grid() {
        for key in KEYS {
            let paint = painter(key).unwrap_or_else(|| panic!("{key} has no path"));
            let surface = ImageSurface::create(Format::ARgb32, 18, 18).unwrap();
            let cr = Context::new(&surface).unwrap();
            cr.set_source_rgba(1.0, 1.0, 1.0, 1.0);
            cr.set_line_width(1.6);
            paint(&cr);
            drop(cr);
            let mut surface = surface;
            surface.flush();
            let data = surface.data().unwrap();
            assert!(data.iter().any(|&b| b != 0), "{key} drew nothing");
        }
    }

    #[test]
    fn unknown_keys_draw_nothing() {
        assert!(!known(""));
        assert!(!known("view-app-grid-symbolic"));
        assert!(known("gear"));
    }
}
