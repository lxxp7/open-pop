//! `pop-osk dump <file.png> [page] [theme] [WxH] [AltGr|Shift]`: renders the keyboard to a PNG, without Wayland (visual check, manual tests).

use crate::keymap;
use crate::layout::{ModKey, Page};
use crate::render::{self, Painter};
use crate::theme::Theme;
use crate::ui::Ui;

pub fn run(args: &[String]) -> Result<(), String> {
    let out = args
        .first()
        .ok_or("usage: dump <file.png> [page] [theme] [WxH] [shift]")?;
    let page = args
        .get(1)
        .map(|p| Page::from_name(p).ok_or(format!("unknown page: {p}")))
        .transpose()?
        .unwrap_or(Page::Letters);
    let theme_key = args.get(2).map(String::as_str).unwrap_or("oled-nebula");
    let (w, h) = args
        .get(3)
        .and_then(|s| s.split_once('x'))
        .and_then(|(a, b)| Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?)))
        .unwrap_or((1920, 410));
    let names = keymap::system_names();
    let layouts = keymap::layout_list(&names, "auto");
    let system = layouts[0].clone();
    let mut ui = Ui::new(names, &system, layouts, page).ok_or("xkb keymap unavailable")?;
    ui.set_size(w as f32, h as f32);
    if args.get(4).map(String::as_str) == Some("shift") {
        ui.mods.set_once(ModKey::Shift);
    }
    let views = ui.views();
    let mut pm = render::new_pixmap(w, h).ok_or("invalid size")?;
    let theme = Theme::from_key(theme_key, true, 1.0);
    let mut painter = Painter::new();
    render::draw(&mut pm, &mut painter, &theme, &views, 1.0);
    if std::env::var_os("POP_OSK_DEBUG").is_some() {
        // "Hot" image (fonts and labels already ready): real cost of a redraw.
        let t = std::time::Instant::now();
        render::draw(&mut pm, &mut painter, &theme, &views, 1.0);
        eprintln!("full redraw: {:?}", t.elapsed());
    }
    render::save_png(&pm, std::path::Path::new(out))
}
