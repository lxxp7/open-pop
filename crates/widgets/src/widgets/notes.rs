use std::time::{Duration, Instant};

use tiny_skia::Pixmap;

use super::{Base, Damage, DrawCtx, Widget};
use crate::render::{fill_round_rect, sk};
use crate::theme::RoleSpec;

const K_BACKSPACE: u32 = 0xff08;
const K_RETURN: u32 = 0xff0d;
const K_KP_ENTER: u32 = 0xff8d;
const K_ESCAPE: u32 = 0xff1b;
const K_LEFT: u32 = 0xff51;
const K_UP: u32 = 0xff52;
const K_RIGHT: u32 = 0xff53;
const K_DOWN: u32 = 0xff54;
const K_HOME: u32 = 0xff50;
const K_END: u32 = 0xff57;
const K_DELETE: u32 = 0xffff;

pub struct Notes {
    base: Base,
    lines: Vec<String>,
    cur: (usize, usize), // (line, column in chars)
    focused: bool,
    save_at: Option<Instant>,
    blink_since: Instant,
}

impl Notes {
    pub fn new(base: Base) -> Self {
        let text = base.cfg.str("text", "");
        let lines: Vec<String> = if text.is_empty() {
            vec![String::new()]
        } else {
            text.split('\n').map(|s| s.to_string()).collect()
        };
        Notes {
            base,
            lines,
            cur: (0, 0),
            focused: false,
            save_at: None,
            blink_since: Instant::now(),
        }
    }

    fn editable(&self) -> bool {
        self.base.cfg.bool("editable", true)
    }

    fn text(&self) -> String {
        self.lines.join("\n")
    }

    fn schedule_save(&mut self) {
        self.save_at = Some(Instant::now() + Duration::from_secs(2));
    }

    fn flush_save(&mut self) {
        self.save_at = None;
        let text = self.text();
        let path = crate::config::config_path();
        let mut cfg = common::config::load_value(&path);
        if !cfg.is_object() {
            return;
        }
        let entry = cfg
            .as_object_mut()
            .and_then(|o| o.get_mut("widgets"))
            .and_then(|w| w.as_object_mut())
            .and_then(|w| w.get_mut("notes"))
            .and_then(|n| n.as_object_mut());
        match entry {
            Some(obj) => {
                obj.insert("text".into(), serde_json::Value::String(text));
            }
            None => return,
        }
        let _ = common::config::save_atomic(&path, &cfg);
    }

    fn clamp_cursor(&mut self) {
        if self.lines.is_empty() {
            self.lines.push(String::new());
        }
        self.cur.0 = self.cur.0.min(self.lines.len() - 1);
        let len = self.lines[self.cur.0].chars().count();
        self.cur.1 = self.cur.1.min(len);
    }

    fn insert_str(&mut self, s: &str) {
        for ch in s.chars() {
            if ch == '\n' {
                self.split_line();
            } else {
                let (l, c) = self.cur;
                let byte = char_byte(&self.lines[l], c);
                self.lines[l].insert(byte, ch);
                self.cur.1 += 1;
            }
        }
        self.schedule_save();
    }

    fn split_line(&mut self) {
        let (l, c) = self.cur;
        let byte = char_byte(&self.lines[l], c);
        let rest = self.lines[l].split_off(byte);
        self.lines.insert(l + 1, rest);
        self.cur = (l + 1, 0);
        self.schedule_save();
    }

    fn backspace(&mut self) {
        let (l, c) = self.cur;
        if c > 0 {
            let byte = char_byte(&self.lines[l], c - 1);
            let end = char_byte(&self.lines[l], c);
            self.lines[l].replace_range(byte..end, "");
            self.cur.1 -= 1;
        } else if l > 0 {
            let prev_len = self.lines[l - 1].chars().count();
            let cur_line = self.lines.remove(l);
            self.lines[l - 1].push_str(&cur_line);
            self.cur = (l - 1, prev_len);
        }
        self.schedule_save();
    }

    fn delete(&mut self) {
        let (l, c) = self.cur;
        let len = self.lines[l].chars().count();
        if c < len {
            let byte = char_byte(&self.lines[l], c);
            let end = char_byte(&self.lines[l], c + 1);
            self.lines[l].replace_range(byte..end, "");
        } else if l + 1 < self.lines.len() {
            let next = self.lines.remove(l + 1);
            self.lines[l].push_str(&next);
        }
        self.schedule_save();
    }
}

impl Widget for Notes {
    fn refresh_hz(&self) -> u32 {
        2
    }

    fn interactive(&self) -> bool {
        true
    }

    fn dirty(&mut self) -> bool {
        if let Some(at) = self.save_at {
            if Instant::now() >= at {
                self.flush_save();
            }
        }
        self.focused
    }

    fn set_focus(&mut self, focused: bool) {
        self.focused = focused;
        self.blink_since = Instant::now();
    }

    fn key(&mut self, keysym: u32, utf8: Option<&str>) -> bool {
        if !self.editable() {
            return false;
        }
        self.clamp_cursor();
        self.blink_since = Instant::now();
        match keysym {
            K_ESCAPE => {
                self.focused = false;
            }
            K_BACKSPACE => self.backspace(),
            K_DELETE => self.delete(),
            K_RETURN | K_KP_ENTER => self.split_line(),
            K_LEFT => {
                if self.cur.1 > 0 {
                    self.cur.1 -= 1;
                } else if self.cur.0 > 0 {
                    self.cur.0 -= 1;
                    self.cur.1 = self.lines[self.cur.0].chars().count();
                }
            }
            K_RIGHT => {
                let len = self.lines[self.cur.0].chars().count();
                if self.cur.1 < len {
                    self.cur.1 += 1;
                } else if self.cur.0 + 1 < self.lines.len() {
                    self.cur = (self.cur.0 + 1, 0);
                }
            }
            K_UP => {
                if self.cur.0 > 0 {
                    self.cur.0 -= 1;
                    self.clamp_cursor();
                }
            }
            K_DOWN => {
                if self.cur.0 + 1 < self.lines.len() {
                    self.cur.0 += 1;
                    self.clamp_cursor();
                }
            }
            K_HOME => self.cur.1 = 0,
            K_END => self.cur.1 = self.lines[self.cur.0].chars().count(),
            _ => {
                if let Some(s) = utf8 {
                    if !s.is_empty() && !s.chars().any(|c| c.is_control() && c != '\n') {
                        self.insert_str(s);
                    }
                }
            }
        }
        true
    }

    fn pointer(&mut self, _x: f64, _y: f64, pressed: bool) -> bool {
        if pressed {
            self.focused = true;
            self.blink_since = Instant::now();
        }
        pressed
    }

    fn teardown(&mut self) {
        if self.save_at.is_some() {
            self.flush_save();
        }
    }

    fn draw(&mut self, pm: &mut Pixmap, w: u32, h: u32, ctx: &mut DrawCtx) -> Damage {
        let (wf, hf) = (w as f32, h as f32);
        let b = &self.base;
        let paper = b
            .cfg
            .opt_str("color1")
            .map(|s| hex_or(&s))
            .unwrap_or([1.0, 0.914, 0.659]);
        let ink = b
            .cfg
            .opt_str("color2")
            .map(|s| hex_or(&s))
            .unwrap_or([0.227, 0.2, 0.125]);
        let opacity = b.cfg.f32("opacity", 0.92).clamp(0.0, 1.0);
        let size = b.cfg.f32("size", 14.0) * b.scale();
        let family = b.style.get_str("font_text", "Fira Sans");

        if b.cfg.bool("paper_shadow", true) {
            fill_round_rect(
                pm,
                3.0,
                6.0,
                wf - 6.0,
                hf - 6.0,
                14.0,
                sk([0.0, 0.0, 0.0], 0.28),
            );
        }
        fill_round_rect(pm, 0.0, 0.0, wf, hf, 14.0, sk(paper, opacity));

        let m = 14.0;
        let line_h = size * 1.45;
        let title_first = b.cfg.bool("title_first_line", true);

        let max_w = wf - 2.0 * m;
        let mut y = m;
        'lines: for (i, line) in self.lines.iter().enumerate() {
            let (spec_size, weight) = if i == 0 && title_first {
                (size * 1.15, 600u16)
            } else {
                (size, 400)
            };
            let spec = RoleSpec {
                family: family.clone(),
                size: spec_size,
                weight,
                upper: false,
                tracking: 0.0,
            };
            let chars: Vec<char> = line.chars().collect();
            let rows = wrap_rows(&chars, max_w, |a, b| {
                let t: String = chars[a..b].iter().collect();
                ctx.text.measure(&t, &spec, false, None).0
            });
            let last = rows.len() - 1;
            for (ri, &(a, e)) in rows.iter().enumerate() {
                if y > hf {
                    break 'lines;
                }
                let text: String = chars[a..e].iter().collect();
                let laid = ctx.text.layout(&text, &spec, false, None);
                ctx.text.draw_line(pm, &laid, m, y, ink, 1.0);

                let col = self.cur.1;
                let here = i == self.cur.0
                    && col >= a
                    && (col < e || (ri == last && col == e) || (col == e && e == a));
                if self.focused && here && self.editable() {
                    let blink = self.blink_since.elapsed().as_millis() % 1060 < 600;
                    if blink {
                        let prefix: String = chars[a..col.min(e)].iter().collect();
                        let pl = ctx.text.layout(&prefix, &spec, false, None);
                        fill_round_rect(pm, m + pl.width, y, 1.6, line_h * 0.86, 0.8, sk(ink, 0.9));
                    }
                }
                y += line_h;
            }
        }

        if !self.focused && self.text().trim().is_empty() {
            let spec = RoleSpec {
                family: family.clone(),
                size,
                weight: 400,
                upper: false,
                tracking: 0.0,
            };
            let laid = ctx
                .text
                .layout("Click to write\u{2026}", &spec, false, None);
            ctx.text
                .draw_line(pm, &laid, m, m, [ink[0], ink[1], ink[2]], 0.45);
        }

        None
    }
}

fn wrap_rows(
    chars: &[char],
    max_w: f32,
    mut width: impl FnMut(usize, usize) -> f32,
) -> Vec<(usize, usize)> {
    let mut rows = Vec::new();
    let mut start = 0;
    while start < chars.len() {
        if width(start, chars.len()) <= max_w {
            rows.push((start, chars.len()));
            return rows;
        }
        let mut end = start + 1;
        while end < chars.len() && width(start, end + 1) <= max_w {
            end += 1;
        }
        if let Some(sp) = (start + 1..=end).rev().find(|&k| chars[k - 1] == ' ') {
            if sp < chars.len() {
                end = sp;
            }
        }
        rows.push((start, end));
        start = end;
    }
    if rows.is_empty() {
        rows.push((0, 0));
    }
    rows
}

fn char_byte(s: &str, n: usize) -> usize {
    s.char_indices()
        .nth(n)
        .map(|(b, _)| b)
        .unwrap_or_else(|| s.len())
}

fn hex_or(s: &str) -> crate::theme::Rgb {
    crate::theme::hex_rgb(
        Some(&serde_json::Value::String(s.to_string())),
        [0.5, 0.5, 0.5],
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::{Base, WCfg};
    use serde_json::Map;

    fn notes(text: &str) -> Notes {
        let mut m = Map::new();
        m.insert("text".into(), serde_json::json!(text));
        Notes::new(Base {
            style: crate::theme::Style::new(None, None),
            cfg: WCfg(m),
        })
    }

    #[test]
    fn wrap_breaks_at_spaces_then_chars() {
        let w = |a: usize, b: usize| (b - a) as f32;
        let c: Vec<char> = "aaa bbb cccccccccc".chars().collect();
        let rows = wrap_rows(&c, 8.0, w);
        assert_eq!(rows, vec![(0, 8), (8, 16), (16, 18)]);
        assert_eq!(wrap_rows(&[], 8.0, w), vec![(0, 0)]);
        let short: Vec<char> = "abc".chars().collect();
        assert_eq!(wrap_rows(&short, 8.0, w), vec![(0, 3)]);
    }

    #[test]
    fn insert_and_backspace() {
        let mut n = notes("");
        n.insert_str("ab");
        assert_eq!(n.text(), "ab");
        assert_eq!(n.cur, (0, 2));
        n.backspace();
        assert_eq!(n.text(), "a");
        assert_eq!(n.cur, (0, 1));
    }

    #[test]
    fn split_and_merge_lines() {
        let mut n = notes("hello");
        n.cur = (0, 2);
        n.split_line();
        assert_eq!(n.lines, vec!["he".to_string(), "llo".to_string()]);
        assert_eq!(n.cur, (1, 0));
        n.backspace();
        assert_eq!(n.lines, vec!["hello".to_string()]);
        assert_eq!(n.cur, (0, 2));
    }

    #[test]
    fn multibyte_cursor() {
        let mut n = notes("é");
        n.cur = (0, 1);
        n.insert_str("x");
        assert_eq!(n.text(), "éx");
        n.backspace();
        n.backspace();
        assert_eq!(n.text(), "");
    }

    #[test]
    fn delete_forward_merges() {
        let mut n = notes("a\nb");
        n.cur = (0, 1);
        n.delete();
        assert_eq!(n.text(), "ab");
    }
}
