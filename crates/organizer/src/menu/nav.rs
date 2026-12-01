//! Menu navigation: view stack and the rows displayed for each.
//!
//! No GTK dependency: the window only draws the [`Row`]s computed here and turns
//! key presses into calls to [`Nav`].

use super::filter::{normalize, rank};
use super::search::{Pkg, MIN_QUERY};
use super::smart;
use super::state::Status;
use super::tree::{children_at, node_at, Action, FlatEntry, Kind, Node, SearchKind};
use crate::appscan::Source;

pub const MAX_ROWS: usize = 60;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UApp {
    pub name: String,
    pub source: Source,
    pub source_ref: Option<String>,
    pub filename: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pending {
    Act(Action),
    Uninstall(UApp),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum View {
    /// Children of the designated node (`[]` = root).
    Level(Vec<usize>),
    Search(SearchKind),
    Uninstall,
    Confirm {
        prompt: String,
        then: Pending,
    },
}

#[derive(Debug, Clone)]
pub struct Nav {
    stack: Vec<View>,
}

impl Default for Nav {
    fn default() -> Self {
        Nav {
            stack: vec![View::Level(Vec::new())],
        }
    }
}

impl Nav {
    pub fn current(&self) -> &View {
        self.stack.last().expect("the root is never removed")
    }

    pub fn depth(&self) -> usize {
        self.stack.len() - 1
    }

    pub fn push(&mut self, view: View) {
        self.stack.push(view);
    }

    /// Goes back one level. `false` if already at the root (the menu must then
    /// close).
    pub fn back(&mut self) -> bool {
        if self.stack.len() > 1 {
            self.stack.pop();
            true
        } else {
            false
        }
    }

    pub fn views(&self) -> &[View] {
        &self.stack
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Target {
    Node(Vec<usize>),
    Pkg(usize),
    App(usize),
    ConfirmYes,
    ConfirmNo,
    Calc(String),
    Web(String),
    Info,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    pub label: String,
    pub hint: String,
    /// Glyph key (see `icons`, `""` = none).
    pub icon: &'static str,
    /// `true` for a submenu (shows `›`).
    pub chevron: bool,
    pub target: Target,
}

impl Row {
    fn plain(label: impl Into<String>, hint: impl Into<String>, target: Target) -> Row {
        Row {
            label: label.into(),
            hint: hint.into(),
            icon: "",
            chevron: false,
            target,
        }
    }

    fn info(label: impl Into<String>) -> Row {
        Row::plain(label, "", Target::Info)
    }

    fn info_hint(label: impl Into<String>, hint: impl Into<String>) -> Row {
        Row::plain(label, hint, Target::Info)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum SearchState {
    #[default]
    Idle,
    Pending,
    Done(Vec<Pkg>),
    Failed(String),
}

pub fn node_hint(n: &Node, st: &Status) -> String {
    let state = match (&n.kind, n.id.as_ref()) {
        (Kind::Action(Action::Quick(q)), _) => q.state_text(st),
        (Kind::Action(Action::SetDark(None)), _) => {
            st.dark.map(|d| String::from(if d { "On" } else { "Off" }))
        }
        (_, "tg-profile") => st.profile.map(|p| String::from(p.label())),
        (_, "updates") => st.updates.map(|(apt, flatpak)| match apt + flatpak {
            0 => String::from("Up to date"),
            1 => String::from("1 available"),
            n => String::from("{n} available").replace("{n}", &n.to_string()),
        }),
        _ => None,
    };
    state.unwrap_or_else(|| {
        if n.desc.is_empty() {
            String::new()
        } else {
            n.desc.to_string()
        }
    })
}

/// Rows of a level. Empty query: the node's children. Otherwise: flat filter
/// over **all** tree entries.
pub fn level_rows(
    tree: &[Node],
    flat: &[FlatEntry],
    path: &[usize],
    query: &str,
    st: &Status,
) -> Vec<Row> {
    if query.trim().is_empty() {
        let Some(children) = children_at(tree, path) else {
            return Vec::new();
        };
        return children
            .iter()
            .enumerate()
            .map(|(i, n)| {
                let mut p = path.to_vec();
                p.push(i);
                Row {
                    label: n.label.to_string(),
                    hint: node_hint(n, st),
                    icon: n.icon,
                    chevron: matches!(n.kind, Kind::Submenu(_)),
                    target: Target::Node(p),
                }
            })
            .collect();
    }
    let rows: Vec<Row> = rank(flat, query)
        .into_iter()
        .take(MAX_ROWS)
        .map(|i| {
            let e = &flat[i];
            Row {
                label: e.label.clone(),
                hint: e.crumbs.clone(),
                icon: e.icon,
                chevron: e.is_submenu,
                target: Target::Node(e.path.clone()),
            }
        })
        .collect();
    if rows.is_empty() {
        vec![Row::info_hint(
            String::from("No result"),
            String::from("Try another word, or press Esc to clear."),
        )]
    } else {
        rows
    }
}

/// Adds the smart-input rows to `rows`: a calculation result ("12*7"), the
/// web search (prefix `?`, `g `, `web `, or as a last resort when nothing
/// matches). `web_ok`: `xdg-open` exists.
pub fn with_smart(rows: Vec<Row>, query: &str, web_ok: bool) -> Vec<Row> {
    let only_empty_notice = rows.len() == 1 && rows[0].target == Target::Info;
    let mut extra = Vec::new();
    if let Some(v) = smart::eval(query) {
        let text = smart::format_number(v);
        extra.push(Row {
            label: format!("= {text}"),
            hint: String::from("Enter: copy the result"),
            icon: "equal",
            chevron: false,
            target: Target::Calc(text),
        });
    }
    let explicit = if web_ok {
        smart::web_query(query)
    } else {
        None
    };
    let fallback = (web_ok
        && explicit.is_none()
        && only_empty_notice
        && extra.is_empty()
        && query.trim().chars().count() >= 2)
        .then(|| query.trim().to_string());
    let web_row = |q: String| Row {
        label: String::from("Search the web for “{q}”").replace("{q}", &q),
        hint: String::from("Opens the browser"),
        icon: "search",
        chevron: false,
        target: Target::Web(q),
    };
    if let Some(q) = fallback {
        // Fallback: the "No results" notice stays first and the web row comes
        // after, **without preselection** (see [`default_selection`]): a stray Enter
        // sends nothing to a search engine.
        let mut out = rows;
        out.push(web_row(q));
        return out;
    }
    let mut after = Vec::new();
    if let Some(q) = explicit {
        // `?` is unambiguous: first. `g ` and `web ` are also word starts
        // ("Web browser"): if the menu has hits, they come first.
        if query.trim_start().starts_with('?') || only_empty_notice {
            extra.push(web_row(q));
        } else {
            after.push(web_row(q));
        }
    }
    if extra.is_empty() && after.is_empty() {
        return rows;
    }
    let mut out = extra;
    if !only_empty_notice {
        out.extend(rows);
    }
    out.extend(after);
    out
}

/// Row selected by default: the first activatable one, except a web search
/// that is not first (the "nothing matches" fallback): that one requires an
/// explicit gesture (down then Enter).
pub fn default_selection(rows: &[Row]) -> Option<usize> {
    let i = rows.iter().position(|r| r.target != Target::Info)?;
    (i == 0 || !matches!(rows[i].target, Target::Web(_))).then_some(i)
}

pub fn search_rows(state: &SearchState) -> Vec<Row> {
    match state {
        SearchState::Idle => vec![Row::info(
            String::from("Type at least {n} characters to search")
                .replace("{n}", &MIN_QUERY.to_string()),
        )],
        SearchState::Pending => vec![Row::info(String::from("Checking…"))],
        SearchState::Failed(e) => vec![Row::info(format!("{} {e}", String::from("Error:")))],
        SearchState::Done(pkgs) if pkgs.is_empty() => vec![Row::info(String::from("No result"))],
        SearchState::Done(pkgs) => pkgs
            .iter()
            .enumerate()
            .map(|(i, p)| Row::plain(p.name.clone(), p.desc.clone(), Target::Pkg(i)))
            .collect(),
    }
}

pub fn uninstall_rows(apps: &[UApp], query: &str) -> Vec<Row> {
    let q = normalize(query);
    let words: Vec<&str> = q.split_whitespace().collect();
    let rows: Vec<Row> = apps
        .iter()
        .enumerate()
        .filter(|(_, a)| {
            let name = normalize(&a.name);
            words.iter().all(|w| name.contains(w))
        })
        .take(MAX_ROWS * 2)
        .map(|(i, a)| Row::plain(a.name.clone(), a.source.label(), Target::App(i)))
        .collect();
    if rows.is_empty() {
        vec![Row::info(String::from("No result"))]
    } else {
        rows
    }
}

/// Confirmation rows: the question (inert), then "Cancel", selected by
/// default so a stray Enter does not power the machine off, then "Confirm".
pub fn confirm_rows(prompt: &str) -> Vec<Row> {
    vec![
        Row::info(prompt),
        Row::plain(String::from("Cancel"), "", Target::ConfirmNo),
        Row::plain(String::from("Confirm"), "", Target::ConfirmYes),
    ]
}

#[cfg(test)]
pub fn breadcrumb(nav: &Nav, tree: &[Node]) -> String {
    crumb_parts(nav, tree).join(" › ")
}

pub fn crumb_parts(nav: &Nav, tree: &[Node]) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    for v in nav.views() {
        match v {
            View::Level(path) if !path.is_empty() => {
                if let Some(n) = node_at(tree, path) {
                    parts.push(n.label.to_string());
                }
            }
            View::Level(_) => {}
            View::Search(SearchKind::Apt) => parts.push(String::from("APT package…")),
            View::Search(SearchKind::Flatpak) => parts.push(String::from("Flatpak…")),
            View::Uninstall => parts.push(String::from("Uninstall")),
            View::Confirm { .. } => {}
        }
    }
    let mut out = vec![String::from("Menu")];
    out.extend(parts);
    out
}

#[derive(Debug, Clone, Copy)]
pub struct FooterCtx {
    pub depth: usize,
    pub has_query: bool,
    pub on_submenu: bool,
    pub numbered: bool,
}

pub fn footer_keys(view: &View, ctx: FooterCtx) -> String {
    let mut keys: Vec<String> = vec![String::from("↑↓ choose")];
    match view {
        View::Confirm { .. } => {
            keys.push(String::from("Enter confirm"));
            keys.push(String::from("Esc cancel"));
            return keys.join(" · ");
        }
        View::Search(_) => keys.push(String::from("Enter install")),
        View::Uninstall => keys.push(String::from("Enter uninstall")),
        View::Level(_) => keys.push(if ctx.on_submenu {
            String::from("Enter or → open")
        } else {
            String::from("Enter confirm")
        }),
    }
    if ctx.depth > 0 && !ctx.has_query {
        keys.push(String::from("← back"));
    }
    if ctx.numbered && !ctx.has_query {
        keys.push(String::from("Alt+1…0 jump"));
    }
    keys.push(if ctx.has_query {
        String::from("Esc clear")
    } else if ctx.depth > 0 {
        String::from("Esc back")
    } else {
        String::from("Esc close")
    });
    keys.join(" · ")
}

pub fn placeholder(view: &View) -> String {
    match view {
        View::Level(_) => String::from("Type to filter, calculate (12*7) or search (? word)…"),
        View::Search(SearchKind::Apt) => String::from("APT package name…"),
        View::Search(SearchKind::Flatpak) => String::from("Flatpak application name…"),
        View::Uninstall => String::from("Filter applications…"),
        View::Confirm { .. } => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::super::tree::{build, flatten, testenv::full};
    use super::*;

    fn setup() -> (Vec<Node>, Vec<FlatEntry>) {
        let tree = build(&full());
        let flat = flatten(&tree);
        (tree, flat)
    }

    #[test]
    fn root_lists_children_with_submenu_chevrons() {
        let (tree, flat) = setup();
        let rows = level_rows(&tree, &flat, &[], "", &Status::default());
        assert_eq!(rows.len(), tree.len());
        assert_eq!(rows[0].label, "Applications");
        assert!(!rows[0].chevron, "feuille");
        assert!(!rows[0].hint.is_empty(), "description");
        assert_eq!(rows[0].icon, "apps");
        let upd = rows.iter().find(|r| r.label == "Updates").unwrap();
        assert!(upd.chevron);
    }

    #[test]
    fn submenu_level_lists_its_children() {
        let (tree, flat) = setup();
        let upd = tree.iter().position(|n| n.id == "updates").unwrap();
        let rows = level_rows(&tree, &flat, &[upd], "", &Status::default());
        assert!(rows.iter().any(|r| r.label.starts_with("Firmware")));
        assert!(rows
            .iter()
            .all(|r| matches!(&r.target, Target::Node(p) if p[0] == upd && p.len() == 2)));
    }

    #[test]
    fn typing_filters_everything_flat_from_any_level() {
        let (tree, flat) = setup();
        let upd = tree.iter().position(|n| n.id == "updates").unwrap();
        let rows = level_rows(&tree, &flat, &[upd], "sound", &Status::default());
        let son = rows
            .iter()
            .find(|r| r.label == "Sound")
            .expect("Sound setting");
        assert_eq!(son.hint, "Settings", "the breadcrumb is shown");
    }

    #[test]
    fn no_match_gives_one_inert_row() {
        let (tree, flat) = setup();
        let rows = level_rows(&tree, &flat, &[], "zzzzzz", &Status::default());
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].target, Target::Info);
    }

    #[test]
    fn back_pops_until_the_root_then_asks_to_close() {
        let mut nav = Nav::default();
        assert_eq!(nav.depth(), 0);
        assert!(!nav.back(), "root: close");
        nav.push(View::Level(vec![3]));
        nav.push(View::Search(SearchKind::Apt));
        assert_eq!(nav.depth(), 2);
        assert!(nav.back());
        assert_eq!(nav.current(), &View::Level(vec![3]));
        assert!(nav.back());
        assert_eq!(nav.current(), &View::Level(vec![]));
        assert!(!nav.back());
    }

    #[test]
    fn breadcrumb_follows_the_stack() {
        let (tree, _) = setup();
        let mut nav = Nav::default();
        assert_eq!(breadcrumb(&nav, &tree), "Menu");
        let inst = tree.iter().position(|n| n.id == "install").unwrap();
        nav.push(View::Level(vec![inst]));
        nav.push(View::Search(SearchKind::Flatpak));
        assert_eq!(breadcrumb(&nav, &tree), "Menu › Install › Flatpak…");
        assert_eq!(crumb_parts(&nav, &tree).len(), 3);
    }

    #[test]
    fn search_rows_cover_each_state() {
        let pkg = |n: &str| Pkg {
            id: n.into(),
            name: n.into(),
            desc: "d".into(),
            remote: String::new(),
        };
        assert_eq!(search_rows(&SearchState::Idle)[0].target, Target::Info);
        assert!(search_rows(&SearchState::Idle)[0].label.contains('2'));
        assert_eq!(search_rows(&SearchState::Pending)[0].label, "Checking…");
        let done = search_rows(&SearchState::Done(vec![pkg("a1"), pkg("b2")]));
        assert_eq!(done.len(), 2);
        assert_eq!(done[1].target, Target::Pkg(1));
        assert_eq!(
            search_rows(&SearchState::Done(vec![]))[0].label,
            "No result"
        );
        assert!(search_rows(&SearchState::Failed("boum".into()))[0]
            .label
            .contains("boum"));
    }

    #[test]
    fn uninstall_rows_filter_by_name_and_keep_original_indices() {
        let app = |n: &str, s| UApp {
            name: n.into(),
            source: s,
            source_ref: None,
            filename: String::new(),
        };
        let apps = vec![
            app("Firefox", Source::Flatpak),
            app("Text editor", Source::Apt),
            app("Steam", Source::Apt),
        ];
        let all = uninstall_rows(&apps, "");
        assert_eq!(all.len(), 3);
        let rows = uninstall_rows(&apps, "editor");
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].target, Target::App(1));
        assert_eq!(rows[0].hint, "apt");
        assert_eq!(uninstall_rows(&apps, "xyz")[0].target, Target::Info);
    }

    #[test]
    fn confirmation_defaults_to_cancel() {
        let rows = confirm_rows("Power off?");
        assert_eq!(
            rows[0].target,
            Target::Info,
            "the question is not activatable"
        );
        assert_eq!(rows[0].label, "Power off?");
        assert_eq!(rows[1].target, Target::ConfirmNo);
        assert_eq!(rows[2].target, Target::ConfirmYes);
    }

    fn ctx(depth: usize, has_query: bool, on_submenu: bool) -> FooterCtx {
        FooterCtx {
            depth,
            has_query,
            on_submenu,
            numbered: true,
        }
    }

    #[test]
    fn footer_lists_the_keys_of_the_current_level() {
        let root = footer_keys(&View::Level(vec![]), ctx(0, false, true));
        assert!(root.contains("Enter or → open") && root.contains("Alt+1…0"));
        assert!(root.ends_with("Esc close"), "{root}");
        assert!(!root.contains("← back"));
        let sub = footer_keys(&View::Level(vec![1]), ctx(1, false, false));
        assert!(sub.contains("Enter confirm") && sub.contains("← back"));
        assert!(sub.ends_with("Esc back"));
        let q = footer_keys(&View::Level(vec![1]), ctx(1, true, false));
        assert!(q.ends_with("Esc clear") && !q.contains("← back") && !q.contains("Alt+"));
        let c = footer_keys(
            &View::Confirm {
                prompt: String::new(),
                then: Pending::Act(Action::OpenGrid),
            },
            ctx(2, false, false),
        );
        assert!(c.contains("Esc cancel"));
    }

    #[test]
    fn smart_rows_add_calculator_and_web() {
        let (tree, flat) = setup();
        let st = Status::default();
        let plain = |q: &str| level_rows(&tree, &flat, &[], q, &st);
        let rows = with_smart(plain("12*7"), "12*7", true);
        assert_eq!(rows[0].target, Target::Calc("84".into()));
        assert_eq!(rows[0].label, "= 84");
        let rows = with_smart(plain("? applications"), "? applications", true);
        assert_eq!(rows[0].target, Target::Web("applications".into()));
        // Nothing matches: the web replaces the dead end, but without
        // preselection (the notice stays first, down then Enter to search).
        let rows = with_smart(plain("zzzzzz"), "zzzzzz", true);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].target, Target::Info);
        assert_eq!(rows[1].target, Target::Web("zzzzzz".into()));
        assert_eq!(default_selection(&rows), None);
        let rows = with_smart(plain("? applications"), "? applications", true);
        assert_eq!(default_selection(&rows), Some(0));
        let rows = with_smart(plain("zzzzzz"), "zzzzzz", false);
        assert_eq!(rows[0].target, Target::Info);
        let rows = with_smart(plain("sound"), "sound", true);
        assert!(rows
            .iter()
            .all(|r| !matches!(r.target, Target::Web(_) | Target::Calc(_))));
        // `g ` / `web `: if the menu has hits, they come first.
        let hits = || {
            vec![
                Row::plain("Web browser", "", Target::Node(vec![0])),
                Row::plain("Web cam", "", Target::Node(vec![1])),
            ]
        };
        let rows = with_smart(hits(), "web b", true);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[2].target, Target::Web("b".into()), "after the menu");
        assert_eq!(default_selection(&rows), Some(0));
        let rows = with_smart(hits(), "g b", true);
        assert_eq!(rows[2].target, Target::Web("b".into()));
        let rows = with_smart(hits(), "?web", true);
        assert_eq!(rows[0].target, Target::Web("web".into()));
        let rows = with_smart(plain("g zzzzzz"), "g zzzzzz", true);
        assert_eq!(rows[0].target, Target::Web("zzzzzz".into()));
        assert_eq!(default_selection(&rows), Some(0));
        let rows = with_smart(plain("q"), "q", true);
        assert!(rows.iter().all(|r| !matches!(r.target, Target::Web(_))) || rows.len() > 1);
    }
}
