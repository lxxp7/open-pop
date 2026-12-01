use tiny_skia::Pixmap;

use super::{Base, Damage, DrawCtx, Widget};
use crate::text::Align;

const DAYS: [&str; 7] = [
    "Monday",
    "Tuesday",
    "Wednesday",
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
];
const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];

pub struct Tm {
    pub sec: i32,
    pub min: i32,
    pub hour: i32,
    pub mday: i32,
    pub mon: usize,  // 0..11
    pub year: i32,   // full year
    pub wday: usize, // 0 = Monday
    pub subsec: f32,
}

pub fn now_tm() -> Tm {
    let dur = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    let t = dur.as_secs() as libc::time_t;
    let mut tm: libc::tm = unsafe { std::mem::zeroed() };
    unsafe {
        libc::localtime_r(&t, &mut tm);
    }
    Tm {
        sec: tm.tm_sec,
        min: tm.tm_min,
        hour: tm.tm_hour,
        mday: tm.tm_mday,
        mon: tm.tm_mon.clamp(0, 11) as usize,
        year: tm.tm_year + 1900,
        wday: ((tm.tm_wday + 6) % 7) as usize,
        subsec: dur.subsec_nanos() as f32 / 1e9,
    }
}

pub fn format_date(fmt: &str, tm: &Tm) -> String {
    let mut out = String::new();
    let mut chars = fmt.chars().peekable();
    while let Some(c) = chars.next() {
        if c != '%' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('A') => out.push_str(DAYS[tm.wday.min(6)]),
            Some('B') => out.push_str(MONTHS[tm.mon.min(11)]),
            Some('a') => out.push_str(&DAYS[tm.wday.min(6)][..3]),
            Some('d') => out.push_str(&format!("{:02}", tm.mday)),
            Some('e') => out.push_str(&format!("{:2}", tm.mday)),
            Some('m') => out.push_str(&format!("{:02}", tm.mon + 1)),
            Some('Y') => out.push_str(&tm.year.to_string()),
            Some('y') => out.push_str(&format!("{:02}", tm.year % 100)),
            Some('H') => out.push_str(&format!("{:02}", tm.hour)),
            Some('M') => out.push_str(&format!("{:02}", tm.min)),
            Some('S') => out.push_str(&format!("{:02}", tm.sec)),
            Some('%') => out.push('%'),
            Some(other) => {
                out.push('%');
                out.push(other);
            }
            None => out.push('%'),
        }
    }
    out
}

pub struct Clock {
    base: Base,
    hz: u32,
    blink: bool,
    last_key: (i32, i32, i32, bool),
}

impl Clock {
    pub fn new(base: Base) -> Self {
        let blink =
            base.cfg.bool("blink_colon", true) && !base.style.get_bool("reduce_motion", false);
        let hz = if blink { 8 } else { 2 };
        Clock {
            base,
            hz,
            blink,
            last_key: (-1, -1, -1, false),
        }
    }
}

impl Widget for Clock {
    fn refresh_hz(&self) -> u32 {
        self.hz
    }

    fn dirty(&mut self) -> bool {
        let tm = now_tm();
        let shows_sec = self.base.cfg.str("second_style", "none") == "digits"
            || self.base.cfg.bool("seconds", false);
        let has_ring = self.base.cfg.str("second_style", "none") == "ring";
        let blink_bucket = if self.blink {
            (tm.subsec * 4.0) as i32
        } else {
            0
        };
        let key = (
            tm.hour * 60 + tm.min,
            if shows_sec || has_ring { tm.sec } else { 0 },
            blink_bucket,
            false,
        );
        if key != self.last_key {
            self.last_key = key;
            true
        } else {
            false
        }
    }

    fn draw(&mut self, pm: &mut Pixmap, w: u32, h: u32, ctx: &mut DrawCtx) -> Damage {
        let b = &self.base;
        let (w, h) = (w as f32, h as f32);
        let tm = now_tm();
        let fmt24 = b.cfg.bool("format24", true);
        let size = b.cfg.f32("size", 92.0);

        let hour = if fmt24 {
            tm.hour
        } else {
            let h12 = tm.hour % 12;
            if h12 == 0 {
                12
            } else {
                h12
            }
        };
        let mut parts: Vec<String> =
            vec![format!("{hour:02}"), ":".into(), format!("{:02}", tm.min)];
        if b.cfg.str("second_style", "none") == "digits" || b.cfg.bool("seconds", false) {
            parts.push(":".into());
            parts.push(format!("{:02}", tm.sec));
        }

        let widths: Vec<(f32, f32)> = parts
            .iter()
            .map(|p| b.measure(ctx, p, "display", Some(size), p != ":"))
            .collect();
        let clock_w: f32 = widths.iter().map(|(x, _)| x).sum();
        let clock_h = widths[0].1;

        let mut suffix = String::new();
        let mut suffix_w = 0.0;
        if !fmt24 {
            suffix = if tm.hour < 12 { "AM" } else { "PM" }.to_string();
            suffix_w = b.measure(ctx, &suffix, "body", Some(size * 0.22), false).0 + size * 0.10;
        }

        let mut date_txt = String::new();
        let mut date_h = 0.0;
        let mut date_w = 0.0;
        let mut gap = 0.0;
        if b.cfg.bool("show_date", true) {
            date_txt = format_date(&b.cfg.str("date_format", "%A %d %B"), &tm);
            if b.cfg.bool("uppercase_date", false) {
                date_txt = date_txt.to_uppercase();
            }
            let dsize = size * b.cfg.f32("date_size_ratio", 0.20);
            let m = b.measure(ctx, &date_txt, "body", Some(dsize), false);
            date_w = m.0;
            date_h = m.1;
            gap = clock_h * b.cfg.f32("date_gap_ratio", 0.08);
        }

        let total_w = (clock_w + suffix_w).max(date_w);
        let total_h = clock_h + gap + date_h;

        let pos = b.cfg.str("position", "top-right");
        let box_x = if pos.ends_with("right") {
            w - total_w
        } else if pos.ends_with("left") {
            0.0
        } else {
            (w - total_w) / 2.0
        };
        let box_y = ((h - total_h) / 2.0).max(0.0);

        b.scrim_around(pm, box_x, box_y, total_w, total_h);

        let mut x = if pos.ends_with("center") {
            box_x + (total_w - clock_w - suffix_w) / 2.0
        } else if pos.ends_with("right") {
            box_x + total_w - clock_w - suffix_w
        } else {
            box_x
        };

        let blink = if b.cfg.bool("blink_colon", true) && !b.style.get_bool("reduce_motion", false)
        {
            let phase = (tm.subsec + tm.sec as f32) * std::f32::consts::TAU;
            0.45 + 0.55 * (0.5 + 0.5 * phase.cos())
        } else {
            1.0
        };

        let ink1 = b.ink_or(1, "color1");
        for (part, (pw, _)) in parts.iter().zip(&widths) {
            let a = b.alpha() * if part == ":" { blink } else { 1.0 };
            b.text(
                ctx,
                pm,
                part,
                x,
                box_y,
                "display",
                Some(size),
                ink1,
                Align::Left,
                a,
                part != ":",
                None,
            );
            x += pw;
        }

        if !suffix.is_empty() {
            b.text(
                ctx,
                pm,
                &suffix,
                x + size * 0.10,
                box_y + clock_h - size * 0.30,
                "body",
                Some(size * 0.22),
                b.ink(3),
                Align::Left,
                b.alpha(),
                false,
                None,
            );
        }

        if !date_txt.is_empty() {
            let dsize = size * b.cfg.f32("date_size_ratio", 0.20);
            let (dx, align) = if pos.ends_with("right") {
                (box_x + total_w, Align::Right)
            } else if pos.ends_with("left") {
                (box_x, Align::Left)
            } else {
                (box_x + total_w / 2.0, Align::Center)
            };
            b.text(
                ctx,
                pm,
                &date_txt,
                dx,
                box_y + clock_h + gap,
                "body",
                Some(dsize),
                b.ink_or(2, "color2"),
                align,
                b.alpha(),
                false,
                None,
            );
        }

        if b.cfg.str("second_style", "none") == "ring" {
            let r = (h * 0.09_f32).max(6.0);
            let cx = box_x + total_w + r + 10.0;
            let cy = box_y + r + 4.0;
            let frac = tm.sec as f32 / 60.0;
            let col = b.c1();
            crate::render::stroke_circle(
                pm,
                cx,
                cy,
                r,
                crate::render::sk(col, 0.18 * b.alpha()),
                2.0,
            );
            crate::render::stroke_arc(
                pm,
                cx,
                cy,
                r,
                -std::f32::consts::FRAC_PI_2,
                -std::f32::consts::FRAC_PI_2 + std::f32::consts::TAU * frac,
                2.0,
                crate::render::sk(col, b.alpha()),
                true,
            );
        }
        None
    }
}
