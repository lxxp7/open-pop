use super::*;

pub(super) fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '.')
}

/// Positions of `old` in `text` as a **whole path**: neither preceded nor followed
/// by a name character (`cosmic-sync-rs` does not match `cosmic-sync-rs2`).
pub(super) fn path_hits<'t>(text: &'t str, old: &'t str) -> impl Iterator<Item = usize> + 't {
    text.match_indices(old).filter_map(move |(i, _)| {
        let before = text[..i].chars().next_back();
        let after = text[i + old.len()..].chars().next();
        (!before.is_some_and(is_name_char) && !after.is_some_and(is_name_char)).then_some(i)
    })
}

pub(crate) fn mentions(text: &str, old: &str) -> bool {
    path_hits(text, old).next().is_some()
}

pub(crate) fn replace_path(text: &str, old: &str, new: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for i in path_hits(text, old) {
        out.push_str(&text[last..i]);
        out.push_str(new);
        last = i + old.len();
    }
    out.push_str(&text[last..]);
    out
}

pub(super) fn replace_all(text: &str, pairs: &[(String, String)]) -> String {
    pairs
        .iter()
        .fold(text.to_string(), |t, (o, n)| replace_path(&t, o, n))
}

/// Like [`replace_all`] for a `.desktop` or a systemd unit: on an
/// `Exec…=` line, a new path containing spaces is quoted
/// (otherwise the command would be split in two).
pub(super) fn replace_exec_aware(text: &str, pairs: &[(String, String)]) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        if !line.trim_start().starts_with("Exec") {
            out.push_str(&replace_all(line, pairs));
            continue;
        }
        let mut cur = line.to_string();
        for (old, new) in pairs
            .iter()
            .filter(|(_, n)| n.contains(char::is_whitespace))
        {
            let mut next = String::with_capacity(cur.len());
            let mut last = 0;
            for i in path_hits(&cur, old) {
                let quoted = cur[..i].ends_with('"');
                let rest_end = cur[i + old.len()..]
                    .find(|c: char| c.is_whitespace() || c == '"')
                    .map_or(cur.len(), |k| i + old.len() + k);
                next.push_str(&cur[last..i]);
                if quoted {
                    next.push_str(new);
                    next.push_str(&cur[i + old.len()..rest_end]);
                } else {
                    next.push('"');
                    next.push_str(new);
                    next.push_str(&cur[i + old.len()..rest_end]);
                    next.push('"');
                }
                last = rest_end;
            }
            next.push_str(&cur[last..]);
            cur = next;
        }
        out.push_str(&replace_all(&cur, pairs));
    }
    out
}

pub(super) fn mentions_any(text: &str, pairs: &[(String, String)]) -> bool {
    pairs.iter().any(|(o, _)| mentions(text, o))
}

pub(super) fn disp(p: &Path) -> String {
    p.display().to_string()
}

pub(super) fn pairs_of(moves: &[&DirMove]) -> Vec<(String, String)> {
    moves.iter().map(|m| (disp(&m.from), disp(&m.to))).collect()
}

pub(super) fn script_pairs(paths: &Paths, moves: &[&DirMove]) -> Vec<(String, String)> {
    let mut v = pairs_of(moves);
    let home = disp(paths.home());
    for m in moves {
        if let Ok(rel) = m.from.strip_prefix(paths.home()) {
            v.push((format!("$HOME/{}", rel.display()), disp(&m.to)));
            v.push((format!("${{HOME}}/{}", rel.display()), disp(&m.to)));
            v.push((format!("{home}/{}", rel.display()), disp(&m.to)));
        }
    }
    v
}
