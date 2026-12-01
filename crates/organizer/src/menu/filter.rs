//! "Type-to-filter": flat search across all entries.
//!
//! Case- and accent-insensitive ("ecrans" finds "\u{c9}crans"). Every query word must
//! appear somewhere (label, breadcrumb or keywords); ranking favours the start
//! of the label.

use super::tree::FlatEntry;

pub fn normalize(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars().flat_map(char::to_lowercase) {
        match c {
            '\u{e0}' | '\u{e2}' | '\u{e4}' | '\u{e1}' | '\u{e3}' => out.push('a'),
            '\u{e9}' | '\u{e8}' | '\u{ea}' | '\u{eb}' => out.push('e'),
            '\u{ee}' | '\u{ef}' | '\u{ed}' => out.push('i'),
            '\u{f4}' | '\u{f6}' | '\u{f3}' | '\u{f5}' => out.push('o'),
            '\u{f9}' | '\u{fb}' | '\u{fc}' | '\u{fa}' => out.push('u'),
            '\u{e7}' => out.push('c'),
            '\u{f1}' => out.push('n'),
            '\u{153}' => out.push_str("oe"),
            'æ' => out.push_str("ae"),
            '’' => out.push('\''),
            _ => out.push(c),
        }
    }
    out
}

fn word_score(label: &str, rest: &str, word: &str) -> Option<u32> {
    if label.starts_with(word) {
        return Some(0);
    }
    if label
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| w.starts_with(word))
    {
        return Some(1);
    }
    if label.contains(word) {
        return Some(2);
    }
    if rest.contains(word) {
        return Some(3);
    }
    None
}

/// Score of an entry for `query` (already normalized), `None` if it does not
/// match.
pub fn score(entry: &FlatEntry, query: &str) -> Option<u32> {
    let label = normalize(&entry.label);
    let rest = normalize(&format!("{} {}", entry.crumbs, entry.keywords));
    let mut total = 0;
    let mut any = false;
    for word in query.split_whitespace() {
        total += word_score(&label, &rest, word)?;
        any = true;
    }
    any.then_some(total)
}

/// Indices of matching entries, best first (tree order on equal score). Empty
/// query => no entries (the caller shows the level).
pub fn rank(entries: &[FlatEntry], query: &str) -> Vec<usize> {
    let q = normalize(query);
    let mut hits: Vec<(u32, usize)> = entries
        .iter()
        .enumerate()
        .filter_map(|(i, e)| score(e, &q).map(|s| (s, i)))
        .collect();
    hits.sort_by_key(|&(s, i)| (s, i));
    hits.into_iter().map(|(_, i)| i).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(label: &str, crumbs: &str, keywords: &str) -> FlatEntry {
        FlatEntry {
            path: vec![0],
            label: label.to_string(),
            crumbs: crumbs.to_string(),
            keywords: keywords.to_string(),
            icon: "",
            is_submenu: false,
        }
    }

    fn sample() -> Vec<FlatEntry> {
        vec![
            entry("Updates", "", "update upgrade"),
            entry("APT only", "Updates", "packages deb"),
            entry("Flatpak only", "Updates", "flathub"),
            entry("Displays", "Settings", "monitor resolution"),
            entry("Shut down", "System", "shutdown"),
        ]
    }

    #[test]
    fn normalize_folds_case_and_accents() {
        assert_eq!(
            normalize("\u{c9}crans \u{c0} \u{c9}teindre"),
            "ecrans a eteindre"
        );
        assert_eq!(normalize("C\u{153}ur"), "coeur");
        assert_eq!(normalize("Fond d\u{2019}\u{e9}cran"), "fond d'ecran");
    }

    #[test]
    fn accents_do_not_matter_in_the_query() {
        let e = sample();
        assert_eq!(rank(&e, "displays"), vec![3]);
        assert_eq!(rank(&e, "D\u{cd}SPLAYS"), vec![3]);
        assert_eq!(rank(&e, "sh\u{fc}t"), vec![4]);
    }

    #[test]
    fn every_word_must_match() {
        let e = sample();
        // "upd" is in the label of 0 and in the breadcrumb of 1 and 2.
        assert_eq!(rank(&e, "upd").len(), 3);
        assert_eq!(rank(&e, "upd flatpak"), vec![2]);
        assert!(rank(&e, "upd nonexistent").is_empty());
    }

    #[test]
    fn label_prefix_beats_keyword_hits() {
        let e = sample();
        // "upgrade" is only a keyword of entry 0.
        assert_eq!(rank(&e, "upgrade"), vec![0]);
        // "only": word prefix in 1 and 2 => tree order.
        assert_eq!(rank(&e, "only"), vec![1, 2]);
        // Label prefix (score 0) before inner word start (score 1).
        let e2 = vec![entry("Pointer touch", "", ""), entry("Touchpad", "", "")];
        assert_eq!(rank(&e2, "touch"), vec![1, 0]);
    }

    #[test]
    fn empty_query_matches_nothing() {
        assert!(rank(&sample(), "").is_empty());
        assert!(rank(&sample(), "   ").is_empty());
    }

    #[test]
    fn keywords_and_breadcrumbs_are_searched() {
        let e = sample();
        assert_eq!(rank(&e, "flathub"), vec![2]);
        assert_eq!(rank(&e, "settings"), vec![3]);
    }
}
