//! Tolerant reader of COSMIC's custom shortcuts file
//! (`~/.config/cosmic/com.system76.CosmicSettings.Shortcuts/v1/custom`, RON).
//!
//! A small parser of `(modifiers: [...], key: ...): Action,` entries that
//! gives the position of each entry in the text, without ever rewriting the
//! file. Shared by the organizer (editing Super / Super+Space) and by
//! `pop-manager` (reading the shortcuts state before and after a migration).

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Binding {
    pub start: usize,
    pub end: usize,
    pub modifiers: Vec<String>,
    pub key: Option<String>,
    pub action: String,
}

impl Binding {
    /// `Super+space`, however the key is written (`"space"` or bare `space`).
    pub fn is_super_space(&self) -> bool {
        self.modifiers.len() == 1
            && self.modifiers[0] == "Super"
            && self
                .key
                .as_deref()
                .is_some_and(|k| k.eq_ignore_ascii_case("space"))
    }

    pub fn is_super_alone(&self) -> bool {
        self.modifiers.len() == 1 && self.modifiers[0] == "Super" && self.key.is_none()
    }

    pub fn spawn_arg(&self) -> Option<String> {
        let inner = self
            .action
            .trim()
            .strip_prefix("Spawn(")?
            .strip_suffix(')')?
            .trim();
        let quoted = inner.strip_prefix('"')?.strip_suffix('"')?;
        Some(ron_unescape(quoted))
    }
}

pub fn ron_unescape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some(n) => out.push(n),
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Skips whitespace and comments (`//...`, `/* ... */`) from `i`.
pub fn skip_trivia(text: &str, mut i: usize) -> usize {
    let b = text.as_bytes();
    loop {
        while i < b.len() && b[i].is_ascii_whitespace() {
            i += 1;
        }
        if text[i..].starts_with("//") {
            i = text[i..].find('\n').map_or(b.len(), |n| i + n);
        } else if text[i..].starts_with("/*") {
            i = text[i + 2..].find("*/").map_or(b.len(), |n| i + 2 + n + 2);
        } else {
            return i;
        }
    }
}

/// Byte of the opener matching the closing of `open` (`(`, `[`, `{`),
/// ignoring strings and comments.
fn match_close(text: &str, open: usize) -> Option<usize> {
    let b = text.as_bytes();
    let mut depth = 0usize;
    let mut i = open;
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'/' if text[i..].starts_with("//") || text[i..].starts_with("/*") => {
                i = skip_trivia(text, i);
                continue;
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
        i += 1;
    }
    None
}

/// End (exclusive) of a value starting at `from`: the next `,` or
/// closing at level 0.
fn value_end(text: &str, from: usize) -> Option<usize> {
    let b = text.as_bytes();
    let mut depth = 0usize;
    let mut i = from;
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\\' {
                        i += 1;
                    }
                    i += 1;
                }
            }
            b'/' if text[i..].starts_with("//") || text[i..].starts_with("/*") => {
                i = skip_trivia(text, i);
                continue;
            }
            b'(' | b'[' | b'{' => depth += 1,
            b')' | b']' | b'}' => {
                if depth == 0 {
                    return Some(i);
                }
                depth -= 1;
            }
            b',' if depth == 0 => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}

fn split_fields(inner: &str) -> Vec<&str> {
    let mut out = Vec::new();
    let mut from = 0;
    while from < inner.len() {
        let Some(end) = value_end(inner, from) else {
            out.push(&inner[from..]);
            break;
        };
        out.push(&inner[from..end]);
        from = end + 1;
    }
    out
}

/// Entries of the file and position of the table's closing brace.
/// `None` if the structure is not that of an entry table.
pub fn scan_bindings(text: &str) -> Option<(Vec<Binding>, usize)> {
    let b = text.as_bytes();
    let mut i = skip_trivia(text, 0);
    if b.get(i) != Some(&b'{') {
        return None;
    }
    i += 1;
    let mut out = Vec::new();
    loop {
        i = skip_trivia(text, i);
        match b.get(i)? {
            b'}' => return Some((out, i)),
            b'(' => {
                let close = match_close(text, i)?;
                let (mods, key) = parse_fields(&text[i + 1..close]);
                let colon = skip_trivia(text, close + 1);
                if b.get(colon) != Some(&b':') {
                    return None;
                }
                let a_start = colon + 1;
                let a_end = value_end(text, a_start)?;
                let end = if b.get(a_end) == Some(&b',') {
                    a_end + 1
                } else {
                    a_end
                };
                out.push(Binding {
                    start: i,
                    end,
                    modifiers: mods,
                    key,
                    action: text[a_start..a_end].trim().to_string(),
                });
                i = end;
            }
            _ => return None,
        }
    }
}

fn parse_fields(inner: &str) -> (Vec<String>, Option<String>) {
    let mut mods = Vec::new();
    let mut key = None;
    for field in split_fields(inner) {
        let Some((name, value)) = field.split_once(':') else {
            continue;
        };
        let value = value.trim();
        match name.trim() {
            "modifiers" => {
                mods = value
                    .trim_start_matches('[')
                    .trim_end_matches(']')
                    .split(',')
                    .map(|m| m.trim().to_string())
                    .filter(|m| !m.is_empty())
                    .collect();
            }
            "key" => {
                let v = value
                    .strip_prefix("Some(")
                    .and_then(|v| v.strip_suffix(')'))
                    .unwrap_or(value)
                    .trim();
                key = Some(v.trim_matches('"').to_string());
            }
            _ => {}
        }
    }
    (mods, key)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RON: &str = "{\n    (\n        modifiers: [\n            Super,\n        ],\n    ): Spawn(\"/a b/launch.sh\"),\n    (\n        modifiers: [\n            Super,\n        ],\n        key: \"space\",\n    ): System(InputSourceSwitch),\n}\n";

    #[test]
    fn scans_entries_and_classifies_super_bindings() {
        let (list, _) = scan_bindings(RON).unwrap();
        assert_eq!(list.len(), 2);
        assert!(list[0].is_super_alone() && !list[0].is_super_space());
        assert_eq!(list[0].spawn_arg().as_deref(), Some("/a b/launch.sh"));
        assert!(list[1].is_super_space() && !list[1].is_super_alone());
        assert_eq!(list[1].spawn_arg(), None);
    }

    #[test]
    fn unexpected_structure_is_none() {
        assert!(scan_bindings("not ron").is_none());
    }
}
