//! Data model of the layouts: pages, rows, keys.
//!
//! Pure (no Wayland, xkb or drawing): testable without a session. Keys of the "letters" page are **physical keys** (evdev codes) whose label comes from the xkb keymap of the active layout (AZERTY `fr`, QWERTY `us`, ...): a single table thus serves all xkb layouts, with their Shift / AltGr levels. The other pages carry literal text.

pub mod code {
    pub const ESC: u32 = 1;
    pub const BACKSPACE: u32 = 14;
    pub const TAB: u32 = 15;
    pub const ENTER: u32 = 28;
    pub const SPACE: u32 = 57;
    pub const F1: u32 = 59;
    pub const F11: u32 = 87;
    pub const F12: u32 = 88;
    pub const HOME: u32 = 102;
    pub const UP: u32 = 103;
    pub const PAGE_UP: u32 = 104;
    pub const LEFT: u32 = 105;
    pub const RIGHT: u32 = 106;
    pub const END: u32 = 107;
    pub const DOWN: u32 = 108;
    pub const PAGE_DOWN: u32 = 109;
    pub const INSERT: u32 = 110;
    pub const DELETE: u32 = 111;
    /// Extra ISO key (`<` `>` on AZERTY).
    pub const ISO: u32 = 86;
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum ModKey {
    Shift,
    Caps,
    AltGr,
    Ctrl,
    Alt,
    Super,
}

impl ModKey {
    pub const ALL: [ModKey; 6] = [
        ModKey::Shift,
        ModKey::Caps,
        ModKey::AltGr,
        ModKey::Ctrl,
        ModKey::Alt,
        ModKey::Super,
    ];
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    Letters,
    Symbols,
    Symbols2,
    Numpad,
    Fn,
    Emoji,
}

impl Page {
    #[cfg(test)]
    pub fn name(self) -> &'static str {
        match self {
            Page::Letters => "letters",
            Page::Symbols => "symbols",
            Page::Symbols2 => "symbols2",
            Page::Numpad => "numpad",
            Page::Fn => "fn",
            Page::Emoji => "emoji",
        }
    }

    pub fn from_name(s: &str) -> Option<Page> {
        Some(match s {
            "letters" => Page::Letters,
            "symbols" => Page::Symbols,
            "symbols2" => Page::Symbols2,
            "numpad" => Page::Numpad,
            "fn" => Page::Fn,
            "emoji" => Page::Emoji,
            _ => return None,
        })
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Action {
    Phys(u32),
    /// Physical key with a fixed label (Backspace, arrows...), repeatable if `repeat`.
    Fixed {
        code: u32,
        label: &'static str,
        repeat: bool,
    },
    Text(&'static str),
    Mod(ModKey),
    Page(Page),
    NextLayout,
    Close,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Look {
    Normal,
    Special,
    Accent,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Key {
    pub action: Action,
    pub w: f32,
    pub look: Look,
}

pub type Row = Vec<Key>;

const fn k(action: Action, w: f32, look: Look) -> Key {
    Key { action, w, look }
}

fn phys(code: u32) -> Key {
    k(Action::Phys(code), 1.0, Look::Normal)
}

fn text(s: &'static str) -> Key {
    k(Action::Text(s), 1.0, Look::Normal)
}

fn text_w(s: &'static str, w: f32) -> Key {
    k(Action::Text(s), w, Look::Normal)
}

fn fixed(code: u32, label: &'static str, w: f32, repeat: bool) -> Key {
    k(
        Action::Fixed {
            code,
            label,
            repeat,
        },
        w,
        Look::Special,
    )
}

fn backspace(w: f32) -> Key {
    fixed(code::BACKSPACE, "⌫", w, true)
}

fn enter(w: f32) -> Key {
    k(
        Action::Fixed {
            code: code::ENTER,
            label: "⏎",
            repeat: false,
        },
        w,
        Look::Accent,
    )
}

fn space(w: f32) -> Key {
    k(
        Action::Fixed {
            code: code::SPACE,
            label: "",
            repeat: true,
        },
        w,
        Look::Normal,
    )
}

fn arrow(code: u32, label: &'static str) -> Key {
    fixed(code, label, 1.0, true)
}

fn modk(m: ModKey, w: f32) -> Key {
    k(Action::Mod(m), w, Look::Special)
}

fn page(p: Page, w: f32) -> Key {
    k(Action::Page(p), w, Look::Special)
}

fn close(w: f32) -> Key {
    k(Action::Close, w, Look::Special)
}

fn range(from: u32, to: u32) -> impl Iterator<Item = Key> {
    (from..=to).map(phys)
}

pub fn page_label(p: Page) -> &'static str {
    match p {
        Page::Letters => "ABC",
        Page::Symbols => "123",
        Page::Symbols2 => "#+=",
        Page::Numpad => "123",
        Page::Fn => "Fn",
        Page::Emoji => "☺",
    }
}

pub fn mod_label(m: ModKey) -> &'static str {
    match m {
        ModKey::Shift => "⇧",
        ModKey::Caps => "⇪",
        ModKey::AltGr => "AltGr",
        ModKey::Ctrl => "Ctrl",
        ModKey::Alt => "Alt",
        ModKey::Super => "Super",
    }
}

/// Maximum number of rows in a page: a row's height depends on it.
pub const MAX_ROWS: usize = 5;

pub fn rows(page_: Page) -> Vec<Row> {
    match page_ {
        Page::Letters => letters(),
        Page::Symbols => symbols(),
        Page::Symbols2 => symbols2(),
        Page::Numpad => numpad(),
        Page::Fn => function_keys(),
        Page::Emoji => emoji(),
    }
}

fn bottom_row(left: Page, extra: Option<Key>) -> Row {
    let mut r = vec![
        page(left, 1.5),
        page(Page::Fn, 1.0),
        modk(ModKey::AltGr, 1.0),
        k(Action::NextLayout, 1.0, Look::Special),
    ];
    r.extend(extra);
    r.extend([
        space(5.5),
        arrow(code::LEFT, "←"),
        arrow(code::RIGHT, "→"),
        close(1.5),
    ]);
    r
}

fn letters() -> Vec<Row> {
    let mut r0: Row = range(2, 13).collect();
    r0.push(backspace(1.5));

    let mut r1: Row = range(16, 27).collect();
    r1.push(fixed(code::DELETE, "Del", 1.5, false));

    let mut r2: Row = vec![modk(ModKey::Caps, 1.0)];
    r2.extend(range(30, 40));
    r2.push(enter(1.5));

    let mut r3: Row = vec![modk(ModKey::Shift, 1.25)];
    r3.push(phys(code::ISO));
    r3.extend(range(44, 53));
    r3.push(modk(ModKey::Shift, 1.25));

    vec![r0, r1, r2, r3, bottom_row(Page::Symbols, None)]
}

fn symbols() -> Vec<Row> {
    let digits = ["1", "2", "3", "4", "5", "6", "7", "8", "9", "0"];
    let mut r0: Row = digits.iter().map(|d| text_w(d, 1.2)).collect();
    r0.push(backspace(1.5));

    let mut r1: Row = ["@", "#", "€", "$", "%", "&", "*", "-", "+", "(", ")", "/"]
        .iter()
        .map(|s| text(s))
        .collect();
    r1.push(fixed(code::DELETE, "Del", 1.5, false));

    let mut r2: Row = ["!", "\"", "'", ":", ";", ",", ".", "?", "_", "=", "~"]
        .iter()
        .map(|s| text(s))
        .collect();
    r2.push(enter(2.5));

    let mut r3: Row = vec![page(Page::Symbols2, 1.5)];
    r3.extend(
        ["<", ">", "[", "]", "{", "}", "\\", "|", "^", "`"]
            .iter()
            .map(|s| text(s)),
    );
    r3.push(backspace(2.0));

    vec![r0, r1, r2, r3, bottom_row(Page::Letters, None)]
}

fn symbols2() -> Vec<Row> {
    let mk = |list: &[&'static str]| -> Row { list.iter().map(|s| text(s)).collect() };
    let mut r0 = mk(&["°", "±", "×", "÷", "²", "³", "µ", "§", "¶", "©", "®", "™"]);
    r0.push(backspace(1.5));
    let r1 = mk(&["¡", "¿", "«", "»", "“", "”", "‘", "’", "…", "–", "—", "•"]);
    let mut r2 = mk(&["≠", "≈", "≤", "≥", "∞", "√", "π", "Ω", "←", "→", "↑", "↓"]);
    r2.push(enter(1.5));
    let mut r3 = vec![page(Page::Symbols, 1.5)];
    r3.extend(mk(&["£", "¥", "¢", "¤", "‰", "¦", "¨", "´", "·", "€"]));
    vec![r0, r1, r2, r3, bottom_row(Page::Letters, None)]
}

fn numpad() -> Vec<Row> {
    let mk = |s: &'static str| text_w(s, 1.5);
    vec![
        vec![mk("7"), mk("8"), mk("9"), mk("/"), backspace(1.5)],
        vec![mk("4"), mk("5"), mk("6"), mk("*"), mk("(")],
        vec![mk("1"), mk("2"), mk("3"), mk("-"), mk(")")],
        vec![mk("0"), mk(","), mk("."), mk("+"), mk("=")],
        vec![
            page(Page::Letters, 1.5),
            fixed(code::LEFT, "←", 1.5, true),
            space(1.5),
            fixed(code::RIGHT, "→", 1.5, true),
            enter(1.5),
        ],
    ]
}

fn function_keys() -> Vec<Row> {
    let mut r0: Row = vec![fixed(code::ESC, "Esc", 1.5, false)];
    r0.extend((0..10).map(|i| fn_key(code::F1 + i, i + 1)));
    r0.push(fn_key(code::F11, 11));
    r0.push(fn_key(code::F12, 12));
    let r1: Row = vec![
        fixed(code::TAB, "Tab", 1.5, true),
        fixed(code::INSERT, "Ins", 1.5, false),
        fixed(code::DELETE, "Del", 1.5, false),
        fixed(code::HOME, "Home", 1.5, false),
        fixed(code::END, "End", 1.5, false),
        fixed(code::PAGE_UP, "Pg ↑", 1.5, true),
        fixed(code::PAGE_DOWN, "Pg ↓", 1.5, true),
        backspace(1.5),
    ];
    let r2: Row = vec![
        modk(ModKey::Ctrl, 1.5),
        modk(ModKey::Alt, 1.5),
        modk(ModKey::Super, 1.5),
        modk(ModKey::AltGr, 1.5),
        modk(ModKey::Shift, 1.5),
        arrow(code::LEFT, "←"),
        arrow(code::UP, "↑"),
        arrow(code::DOWN, "↓"),
        arrow(code::RIGHT, "→"),
    ];
    let r3: Row = vec![page(Page::Letters, 1.5), space(8.0), enter(2.0), close(2.0)];
    vec![r0, r1, r2, r3]
}

fn fn_key(code: u32, n: u32) -> Key {
    let label: &'static str = match n {
        1 => "F1",
        2 => "F2",
        3 => "F3",
        4 => "F4",
        5 => "F5",
        6 => "F6",
        7 => "F7",
        8 => "F8",
        9 => "F9",
        10 => "F10",
        11 => "F11",
        _ => "F12",
    };
    fixed(code, label, 1.0, false)
}

fn emoji() -> Vec<Row> {
    const E: [[&str; 10]; 4] = [
        ["😀", "😂", "😊", "😍", "😘", "😉", "😎", "🤔", "😢", "😡"],
        ["👍", "👎", "👏", "🙏", "💪", "👋", "🤝", "✌️", "👌", "🙌"],
        ["❤️", "💔", "🔥", "⭐", "✨", "🎉", "🎁", "✅", "❌", "⚠️"],
        ["🍕", "☕", "🍺", "🎂", "🚗", "🏠", "💻", "📱", "📷", "💡"],
    ];
    let mut out: Vec<Row> = E
        .iter()
        .map(|row| row.iter().map(|e| text_w(e, 1.2)).collect())
        .collect();
    out[0].push(backspace(1.5));
    out.push(vec![
        page(Page::Letters, 1.5),
        space(6.0),
        enter(1.5),
        close(1.5),
    ]);
    out
}

pub fn row_width(row: &Row) -> f32 {
    row.iter().map(|k| k.w).sum()
}

pub fn page_width(rows: &[Row]) -> f32 {
    rows.iter().map(row_width).fold(0.0, f32::max)
}

/// Page to open for a field of type `purpose` (text-input-v3 `content_purpose`): numpad for numbers, phones, dates.
pub fn page_for_purpose(purpose: u32) -> Page {
    match purpose {
        // digits, number, phone, date, time, datetime
        2 | 3 | 4 | 9 | 10 | 11 => Page::Numpad,
        _ => Page::Letters,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PAGES: [Page; 6] = [
        Page::Letters,
        Page::Symbols,
        Page::Symbols2,
        Page::Numpad,
        Page::Fn,
        Page::Emoji,
    ];

    #[test]
    fn every_page_fits_in_five_rows_and_is_not_empty() {
        for p in PAGES {
            let r = rows(p);
            assert!(!r.is_empty() && r.len() <= MAX_ROWS, "{p:?}");
            assert!(r.iter().all(|row| !row.is_empty()), "{p:?}");
        }
    }

    #[test]
    fn letter_rows_have_the_same_width() {
        let r = rows(Page::Letters);
        for row in &r {
            assert!((row_width(row) - 13.5).abs() < 1e-4, "{}", row_width(row));
        }
    }

    #[test]
    fn every_page_has_a_way_back_or_a_close() {
        for p in PAGES {
            let flat: Vec<Key> = rows(p).into_iter().flatten().collect();
            assert!(
                flat.iter().any(|k| matches!(k.action, Action::Close))
                    || flat.iter().any(|k| matches!(k.action, Action::Page(_))),
                "{p:?}"
            );
        }
        for p in PAGES.into_iter().filter(|p| *p != Page::Letters) {
            assert!(
                rows(p)
                    .into_iter()
                    .flatten()
                    .any(|k| k.action == Action::Page(Page::Letters))
                    || p == Page::Symbols2,
                "{p:?}"
            );
        }
    }

    #[test]
    fn widths_are_positive() {
        for p in PAGES {
            assert!(rows(p).iter().flatten().all(|k| k.w > 0.0));
        }
    }

    #[test]
    fn purpose_picks_numpad() {
        assert_eq!(page_for_purpose(0), Page::Letters);
        assert_eq!(page_for_purpose(6), Page::Letters);
        assert_eq!(page_for_purpose(3), Page::Numpad);
        assert_eq!(page_for_purpose(4), Page::Numpad);
    }

    #[test]
    fn page_names_roundtrip() {
        for p in PAGES {
            assert_eq!(Page::from_name(p.name()), Some(p));
        }
        assert_eq!(Page::from_name("zzz"), None);
    }
}
