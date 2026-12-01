//! Reading and applying display state via `cosmic-randr`.
//!
//! Output selection: the config `output` if active, else the **first** listed output (`cosmic-randr`
//! order, not alphabetical). Applying a transform is idempotent.

use crate::config::Config;
use common::process;
use std::time::Duration;

const LIST_TIMEOUT: Duration = Duration::from_secs(10);
const APPLY_TIMEOUT: Duration = Duration::from_secs(15);

#[derive(Debug, Clone)]
pub struct Head {
    /// Connector name (`eDP-1`, `DP-1`...).
    pub name: String,
    /// Mode courant `(largeur, hauteur)`.
    pub mode: Option<(u32, u32)>,
    /// Transformation courante (`normal`, `rotate90`…).
    pub transform: String,
}

#[derive(Debug, Default)]
pub struct State {
    heads: Vec<Head>,
}

impl State {
    pub fn is_empty(&self) -> bool {
        self.heads.is_empty()
    }

    fn get(&self, name: &str) -> Option<&Head> {
        self.heads.iter().find(|h| h.name == name)
    }

    /// Screen to drive: the one named in the config if active, otherwise the
    /// first of the list. `None` if no screen.
    pub fn pick(&self, cfg: &Config) -> Option<&Head> {
        let want = cfg.output.trim();
        if !want.is_empty() {
            if let Some(h) = self.get(want) {
                return Some(h);
            }
        }
        self.heads.first()
    }
}

/// Strips SGR sequences (`\x1b[...m`), equivalent to `re.sub(r"\x1b\[[0-9;]*m", ...)`.
fn strip_ansi(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut chars = input.chars();
    while let Some(c) = chars.next() {
        if c != '\x1b' {
            out.push(c);
            continue;
        }
        if chars.next() != Some('[') {
            continue;
        }
        // Consumes the numeric parameters up to the final 'm'.
        for p in chars.by_ref() {
            if !p.is_ascii_digit() && p != ';' {
                break;
            }
        }
    }
    out
}

fn parse_mode(s: &str) -> Option<(u32, u32)> {
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if !bytes[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let w_start = i;
        while i < bytes.len() && bytes[i].is_ascii_digit() {
            i += 1;
        }
        let w: u32 = match s[w_start..i].parse() {
            Ok(w) => w,
            Err(_) => continue,
        };
        let mut j = i;
        while j < bytes.len() && bytes[j] == b' ' {
            j += 1;
        }
        if j >= bytes.len() || (bytes[j] != b'x' && bytes[j] != b'X') {
            continue;
        }
        j += 1;
        while j < bytes.len() && bytes[j] == b' ' {
            j += 1;
        }
        let h_start = j;
        while j < bytes.len() && bytes[j].is_ascii_digit() {
            j += 1;
        }
        if j > h_start {
            if let Ok(h) = s[h_start..j].parse::<u32>() {
                return Some((w, h));
            }
        }
    }
    None
}

fn parse_list(stdout: &str) -> State {
    let text = strip_ansi(stdout);
    let mut heads: Vec<Head> = Vec::new();
    let mut current: Option<usize> = None;

    for raw in text.lines() {
        let line = raw.trim_end();
        if line.is_empty() {
            continue;
        }
        if !line.starts_with(' ') {
            // Header line: "<name> (enabled) ...".
            let name = line.split_whitespace().next().unwrap_or_default();
            if line.contains("(enabled)") {
                heads.push(Head {
                    name: name.to_string(),
                    mode: None,
                    transform: "normal".to_string(),
                });
                current = Some(heads.len() - 1);
            } else {
                current = None;
            }
            continue;
        }
        let Some(idx) = current else { continue };
        let stripped = line.trim();
        if let Some(rest) = stripped.strip_prefix("Transform:") {
            heads[idx].transform = rest.trim().to_string();
        } else if stripped.contains("(current)") {
            if let Some(mode) = parse_mode(stripped) {
                heads[idx].mode = Some(mode);
            }
        }
    }

    State { heads }
}

/// `{output: Head}` for the active screens. Empty if `cosmic-randr` fails.
pub fn state() -> State {
    match process::run("cosmic-randr", &["list"], LIST_TIMEOUT) {
        Ok(out) if out.ok() => parse_list(&out.stdout),
        _ => State::default(),
    }
}

/// Applies a transform. `Ok(msg)` describes what was done, `Err(msg)` the failure.
pub fn apply_transform(transform: &str, cfg: &Config) -> Result<String, String> {
    let st = state();
    if st.is_empty() {
        return Err("no screen detected (cosmic-randr unavailable?)".to_string());
    }
    let head = st.pick(cfg).ok_or_else(|| "no active screen".to_string())?;

    if head.transform == transform {
        return Ok(format!("{} already in {transform}", head.name));
    }
    let (w, h) = head
        .mode
        .ok_or_else(|| format!("current mode not found for {}", head.name))?;

    let (ws, hs) = (w.to_string(), h.to_string());
    let args = [
        "mode",
        "--transform",
        transform,
        head.name.as_str(),
        ws.as_str(),
        hs.as_str(),
    ];
    match process::run("cosmic-randr", &args, APPLY_TIMEOUT) {
        Ok(out) if out.ok() => Ok(format!("{} -> {transform}", head.name)),
        Ok(out) => Err(out.error_message()),
        Err(e) => Err(e.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\u{1b}[1meDP-1\u{1b}[0m \u{1b}[1;32m(enabled)\u{1b}[0m\n  Make: \u{1b}[0mAUO\n  Transform: \u{1b}[0mnormal\n\n  Modes:\u{1b}[0m\n    \u{1b}[35m1920x1200\u{1b}[0m @ \u{1b}[36m60.000 Hz\u{1b}[0m (current) (preferred)\n    \u{1b}[35m1280x720\u{1b}[0m @ 60.000 Hz\nHDMI-A-1 (disabled)\n";

    #[test]
    fn parses_enabled_head() {
        let st = parse_list(SAMPLE);
        assert_eq!(st.heads.len(), 1);
        assert_eq!(st.heads[0].name, "eDP-1");
        assert_eq!(st.heads[0].transform, "normal");
        assert_eq!(st.heads[0].mode, Some((1920, 1200)));
    }

    #[test]
    fn strip_ansi_removes_sgr() {
        assert_eq!(strip_ansi("\u{1b}[1;32mok\u{1b}[0m"), "ok");
    }

    #[test]
    fn parse_mode_variants() {
        assert_eq!(
            parse_mode("1920x1080 @ 60 Hz (current)"),
            Some((1920, 1080))
        );
        assert_eq!(parse_mode("  800 x 600 "), Some((800, 600)));
        assert_eq!(parse_mode("no mode here"), None);
    }

    /// On a real COSMIC machine: `cosmic-randr list` must produce at
    /// least one screen with a usable mode and transformation.
    #[test]
    fn real_cosmic_randr_is_parseable() {
        let out = match common::process::run("cosmic-randr", &["list"], LIST_TIMEOUT) {
            Ok(o) if o.ok() => o,
            _ => return, // no COSMIC session: test skipped
        };
        let st = parse_list(&out.stdout);
        assert!(!st.is_empty(), "no active screen parsed");
        let head = st.pick(&Config::default()).unwrap();
        assert!(
            head.mode.is_some(),
            "current mode not found for {}",
            head.name
        );
        assert!(!head.transform.is_empty());
    }

    #[test]
    fn pick_prefers_config_then_first() {
        let st = State {
            heads: vec![
                Head {
                    name: "DP-1".into(),
                    mode: None,
                    transform: "normal".into(),
                },
                Head {
                    name: "eDP-1".into(),
                    mode: None,
                    transform: "normal".into(),
                },
            ],
        };
        let mut cfg = Config::default();
        assert_eq!(st.pick(&cfg).unwrap().name, "DP-1"); // first listed
        cfg.output = "eDP-1".into();
        assert_eq!(st.pick(&cfg).unwrap().name, "eDP-1");
        cfg.output = "absent".into();
        assert_eq!(st.pick(&cfg).unwrap().name, "DP-1"); // falls back to the first
    }
}
