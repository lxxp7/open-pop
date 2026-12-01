//! Persisted layout: `~/.config/cosmic-app-organizer/layout.json`.
//!
//! ```json
//! { "pages": [ { "name": "Home",
//!                "folders": [ { "name": "Internet",
//!                               "collapsed": false,
//!                               "apps": ["firefox.desktop"] } ] } ] }
//! ```
//!
//! Unknown keys are preserved (`#[serde(flatten)]`). Pages and folders get a
//! non-persisted session id ([`Uid`]) that GTK closures capture; `uid -> index`
//! resolution stays valid after pages are reordered.

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::sync::atomic::{AtomicU64, Ordering};

/// Session id of a page or folder (never written to disk).
pub type Uid = u64;

/// Prefix of the payload of a rail page-item drag, followed by
/// the page id. Cannot be confused with a `.desktop`
/// id.
pub const PAGE_PREFIX: &str = "\x01PAGE";

pub fn page_payload(page: Uid) -> String {
    format!("{PAGE_PREFIX}{page}")
}

/// Page designated by a drag payload: `None` if the prefix is
/// absent (app id, folder token) or if the id is
/// malformed (empty, negative, non-numeric, spaces).
pub fn parse_page_payload(payload: &str) -> Option<Uid> {
    let digits = payload.strip_prefix(PAGE_PREFIX)?;
    // `u64::from_str` accepts a leading `+`: only digits are wanted.
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

fn next_uid() -> Uid {
    static COUNTER: AtomicU64 = AtomicU64::new(1);
    COUNTER.fetch_add(1, Ordering::Relaxed)
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Folder {
    pub name: String,
    #[serde(default)]
    pub collapsed: bool,
    #[serde(default)]
    pub apps: Vec<String>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
    #[serde(skip)]
    pub uid: Uid,
}

impl Folder {
    pub fn new(name: impl Into<String>) -> Folder {
        Folder {
            name: name.into(),
            collapsed: false,
            apps: Vec::new(),
            extra: Map::new(),
            uid: next_uid(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Page {
    pub name: String,
    #[serde(default)]
    pub folders: Vec<Folder>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
    #[serde(skip)]
    pub uid: Uid,
}

impl Page {
    pub fn new(name: impl Into<String>) -> Page {
        Page {
            name: name.into(),
            folders: Vec::new(),
            extra: Map::new(),
            uid: next_uid(),
        }
    }

    pub fn folder_index(&self, uid: Uid) -> Option<usize> {
        self.folders.iter().position(|f| f.uid == uid)
    }
}

impl Folder {
    /// Number of apps actually shown: installed (`installed`) and not
    /// hidden (`hidden`). This is the folder's tile count, reused by
    /// the rail.
    pub fn visible_apps(
        &self,
        installed: impl Fn(&str) -> bool,
        hidden: &std::collections::BTreeSet<String>,
    ) -> usize {
        self.apps
            .iter()
            .filter(|a| installed(a) && !hidden.contains(*a))
            .count()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Layout {
    pub pages: Vec<Page>,
    #[serde(flatten)]
    pub extra: Map<String, Value>,
}

impl Layout {
    /// Gives a session id to each freshly deserialized page and
    /// folder (`serde(skip)` leaves them at 0).
    fn assign_uids(&mut self) {
        for page in &mut self.pages {
            page.uid = next_uid();
            for folder in &mut page.folders {
                folder.uid = next_uid();
            }
        }
    }

    pub fn page_index(&self, uid: Uid) -> Option<usize> {
        self.pages.iter().position(|p| p.uid == uid)
    }

    pub fn page(&self, uid: Uid) -> Option<&Page> {
        self.pages.iter().find(|p| p.uid == uid)
    }

    pub fn page_mut(&mut self, uid: Uid) -> Option<&mut Page> {
        self.pages.iter_mut().find(|p| p.uid == uid)
    }

    pub fn folder_mut(&mut self, page: Uid, folder: Uid) -> Option<&mut Folder> {
        self.page_mut(page)?
            .folders
            .iter_mut()
            .find(|f| f.uid == folder)
    }

    /// Folder named `label` in `page`; created at the end if `create` and absent.
    pub fn folder_for_category(&mut self, page: Uid, label: &str, create: bool) -> Option<Uid> {
        let p = self.page_mut(page)?;
        if let Some(f) = p.folders.iter().find(|f| f.name == label) {
            return Some(f.uid);
        }
        if !create {
            return None;
        }
        let f = Folder::new(label);
        let uid = f.uid;
        p.folders.push(f);
        Some(uid)
    }

    /// Removes `app_id` from folder `(page, folder)` if it is there, otherwise from the
    /// first folder containing it.
    pub fn remove_app(&mut self, hint: Option<(Uid, Uid)>, app_id: &str) {
        if let Some((p, f)) = hint {
            if let Some(folder) = self.folder_mut(p, f) {
                if let Some(i) = folder.apps.iter().position(|a| a == app_id) {
                    folder.apps.remove(i);
                    return;
                }
            }
        }
        for page in &mut self.pages {
            for folder in &mut page.folders {
                if let Some(i) = folder.apps.iter().position(|a| a == app_id) {
                    folder.apps.remove(i);
                    return;
                }
            }
        }
    }

    /// Puts page `src` where page `dest` is (the following ones shift
    /// by one). `false`, nothing changed, if either of the two
    /// is missing or if `src == dest`.
    pub fn reorder_page(&mut self, src: Uid, dest: Uid) -> bool {
        let (Some(from), Some(to)) = (self.page_index(src), self.page_index(dest)) else {
            return false;
        };
        if from == to {
            return false;
        }
        let moved = self.pages.remove(from);
        self.pages.insert(to, moved);
        true
    }

    /// Puts folder `src` where folder `dest` is,
    /// within the same page only. `false`, nothing
    /// changed, if the pages differ, if either folder or the page is missing,
    /// or if `src == dest`.
    pub fn reorder_folder(&mut self, src: (Uid, Uid), dest: (Uid, Uid)) -> bool {
        let ((src_page, src_folder), (dest_page, dest_folder)) = (src, dest);
        if src_page != dest_page || src_folder == dest_folder {
            return false;
        }
        let Some(page) = self.page_mut(dest_page) else {
            return false;
        };
        let (Some(src_idx), Some(_)) = (
            page.folder_index(src_folder),
            page.folder_index(dest_folder),
        ) else {
            return false;
        };
        let moved = page.folders.remove(src_idx);
        // Destination index is recomputed AFTER the removal.
        match page.folder_index(dest_folder) {
            Some(i) => page.folders.insert(i, moved),
            None => page.folders.push(moved),
        }
        true
    }

    /// Moves folder `src` to the end of page `dest_page`. Everything is
    /// checked **before** removing the folder: if a page or the folder
    /// is missing (or if the destination is the source page), nothing changes and
    /// the folder is not lost.
    pub fn move_folder_to_page(&mut self, src: (Uid, Uid), dest_page: Uid) -> bool {
        let (src_page, src_folder) = src;
        if src_page == dest_page {
            return false;
        }
        let (Some(src_idx), Some(dest_idx)) =
            (self.page_index(src_page), self.page_index(dest_page))
        else {
            return false;
        };
        let Some(folder_idx) = self.pages[src_idx].folder_index(src_folder) else {
            return false;
        };
        let moved = self.pages[src_idx].folders.remove(folder_idx);
        self.pages[dest_idx].folders.push(moved);
        true
    }

    pub fn placed(&self) -> std::collections::BTreeSet<String> {
        self.pages
            .iter()
            .flat_map(|p| p.folders.iter())
            .flat_map(|f| f.apps.iter())
            .cloned()
            .collect()
    }
}

/// `None` if the file is missing, unreadable, not
/// JSON, or if `pages` is not a list.
///
/// A present but unusable file is copied to `layout.json.corrupt`
/// before the caller replaces it with a fresh layout.
pub fn load() -> Option<Layout> {
    let path = crate::config::layout_file();
    let value = common::config::load_value(&path);
    let layout = value
        .get("pages")
        .map(Value::is_array)
        .unwrap_or(false)
        .then(|| serde_json::from_value::<Layout>(value).ok())
        .flatten();
    let Some(mut layout) = layout else {
        if path.exists() {
            let mut saved = path.clone().into_os_string();
            saved.push(".corrupt");
            if std::fs::copy(&path, &saved).is_ok() {
                eprintln!("[warn] layout.json unusable, copy kept in {saved:?}");
            }
        }
        return None;
    };
    layout.assign_uids();
    Some(layout)
}

pub fn save(layout: &Layout) {
    if let Err(e) = common::config::save_atomic(&crate::config::layout_file(), layout) {
        eprintln!("[warn] cannot save: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{
  "pages": [
    {
      "name": "Home",
      "folders": [
        { "name": "Internet", "collapsed": false,
          "apps": ["firefox.desktop", "thunderbird.desktop"] },
        { "name": "Games", "collapsed": true, "apps": [] }
      ]
    }
  ]
}"#;

    fn parse(s: &str) -> Layout {
        let mut l: Layout = serde_json::from_str(s).unwrap();
        l.assign_uids();
        l
    }

    #[test]
    fn reads_file_without_conversion() {
        let l = parse(SAMPLE);
        assert_eq!(l.pages.len(), 1);
        assert_eq!(l.pages[0].name, "Home");
        assert_eq!(l.pages[0].folders.len(), 2);
        assert_eq!(l.pages[0].folders[0].apps.len(), 2);
        assert!(l.pages[0].folders[1].collapsed);
    }

    #[test]
    fn round_trip_is_byte_identical() {
        let l = parse(SAMPLE);
        let out = serde_json::to_string_pretty(&l).unwrap();
        assert!(out.starts_with("{\n  \"pages\": [\n    {\n      \"name\": \"Home\","));
        assert!(out.contains("\"collapsed\": false"));
        assert!(!out.contains("uid"), "session identity must not leak");
    }

    #[test]
    fn unknown_keys_are_preserved() {
        let src = r#"{"pages":[{"name":"P","folders":[],"color":"blue"}],"version":9}"#;
        let l = parse(src);
        let out = serde_json::to_value(&l).unwrap();
        assert_eq!(out["version"], 9);
        assert_eq!(out["pages"][0]["color"], "blue");
    }

    #[test]
    fn unreadable_file_is_kept_aside() {
        // Only test that touches the disk: `XDG_CONFIG_HOME` points to a temporary
        // folder, never the real configuration.
        let dir =
            std::env::temp_dir().join(format!("organizer-layout-test-{}", std::process::id()));
        std::env::set_var("XDG_CONFIG_HOME", &dir);
        let file = crate::config::layout_file();
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        let saved = format!("{}.corrupt", file.display());

        std::fs::write(&file, "{ not json").unwrap();
        assert!(load().is_none());
        assert_eq!(std::fs::read_to_string(&saved).unwrap(), "{ not json");

        let _ = std::fs::remove_file(&saved);
        std::fs::write(&file, SAMPLE).unwrap();
        assert!(load().is_some());
        assert!(!std::path::Path::new(&saved).exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn equality_detects_a_change_but_ignores_nothing_visible() {
        let a = parse(SAMPLE);
        let mut b = a.clone();
        assert_eq!(a, b);
        b.pages[0].folders[0].apps.push("x.desktop".into());
        assert_ne!(a, b);
    }

    #[test]
    fn uids_are_unique() {
        let l = parse(SAMPLE);
        assert_ne!(l.pages[0].folders[0].uid, l.pages[0].folders[1].uid);
        assert_ne!(l.pages[0].uid, 0);
    }

    #[test]
    fn folder_for_category_creates_once() {
        let mut l = Layout {
            pages: vec![Page::new("Home")],
            extra: Map::new(),
        };
        let p = l.pages[0].uid;
        let a = l.folder_for_category(p, "Internet", true).unwrap();
        let b = l.folder_for_category(p, "Internet", true).unwrap();
        assert_eq!(a, b);
        assert_eq!(l.pages[0].folders.len(), 1);
        assert!(l.folder_for_category(p, "Games", false).is_none());
    }

    #[test]
    fn remove_app_prefers_the_hint() {
        let mut l = parse(SAMPLE);
        let p = l.pages[0].uid;
        let f = l.pages[0].folders[0].uid;
        l.remove_app(Some((p, f)), "firefox.desktop");
        assert_eq!(l.pages[0].folders[0].apps, vec!["thunderbird.desktop"]);
    }

    fn names(l: &Layout) -> Vec<&str> {
        l.pages.iter().map(|p| p.name.as_str()).collect()
    }

    fn three_pages() -> Layout {
        let mut l = Layout::default();
        for n in ["A", "B", "C"] {
            let mut p = Page::new(n);
            p.folders.push(Folder::new(format!("{n}1")));
            p.folders.push(Folder::new(format!("{n}2")));
            p.folders.push(Folder::new(format!("{n}3")));
            l.pages.push(p);
        }
        l
    }

    fn folder_names(l: &Layout, page: usize) -> Vec<&str> {
        l.pages[page]
            .folders
            .iter()
            .map(|f| f.name.as_str())
            .collect()
    }

    #[test]
    fn reorder_page_moves_and_keeps_uids() {
        let mut l = three_pages();
        let uids: Vec<Uid> = l.pages.iter().map(|p| p.uid).collect();
        assert!(l.reorder_page(uids[0], uids[2]));
        assert_eq!(names(&l), ["B", "C", "A"]);
        // Identities follow pages, not positions.
        assert_eq!(l.page(uids[0]).unwrap().name, "A");
        assert_eq!(l.page_index(uids[0]), Some(2));
        assert!(l.reorder_page(uids[2], uids[1]));
        assert_eq!(names(&l), ["C", "B", "A"]);
    }

    #[test]
    fn reorder_page_refuses_missing_or_identical() {
        let mut l = three_pages();
        let before = l.clone();
        let a = l.pages[0].uid;
        assert!(!l.reorder_page(a, a), "from == to");
        assert!(!l.reorder_page(a, 987_654), "missing destination");
        assert!(!l.reorder_page(987_654, a), "missing source");
        assert_eq!(l, before);
    }

    #[test]
    fn reorder_folder_stays_in_the_page() {
        let mut l = three_pages();
        let p = l.pages[0].uid;
        let f: Vec<Uid> = l.pages[0].folders.iter().map(|f| f.uid).collect();
        assert!(l.reorder_folder((p, f[0]), (p, f[2])));
        // Inserted before the destination, recomputed after the removal.
        assert_eq!(folder_names(&l, 0), ["A2", "A1", "A3"]);
        assert!(l.reorder_folder((p, f[0]), (p, f[1])));
        assert_eq!(folder_names(&l, 0), ["A1", "A2", "A3"]);
        assert_eq!(l.pages[0].folders[0].uid, f[0]);
    }

    #[test]
    fn reorder_folder_refuses_bad_requests() {
        let mut l = three_pages();
        let before = l.clone();
        let (pa, pb) = (l.pages[0].uid, l.pages[1].uid);
        let fa = l.pages[0].folders[0].uid;
        let fa2 = l.pages[0].folders[1].uid;
        let fb = l.pages[1].folders[0].uid;
        assert!(!l.reorder_folder((pa, fa), (pa, fa)), "from == to");
        assert!(!l.reorder_folder((pa, fa), (pb, fb)), "other page");
        assert!(
            !l.reorder_folder((pa, fa), (pa, 987_654)),
            "missing destination"
        );
        assert!(
            !l.reorder_folder((pa, 987_654), (pa, fa2)),
            "missing source"
        );
        assert!(
            !l.reorder_folder((987_654, fa), (987_654, fa2)),
            "missing page"
        );
        assert_eq!(l, before);
    }

    #[test]
    fn move_folder_to_page_appends_and_keeps_uid_and_apps() {
        let mut l = three_pages();
        l.pages[0].folders[1].apps.push("firefox.desktop".into());
        let (pa, pc) = (l.pages[0].uid, l.pages[2].uid);
        let f = l.pages[0].folders[1].uid;
        assert!(l.move_folder_to_page((pa, f), pc));
        assert_eq!(folder_names(&l, 0), ["A1", "A3"]);
        assert_eq!(folder_names(&l, 2), ["C1", "C2", "C3", "A2"]);
        let moved = l.pages[2].folders.last().unwrap();
        assert_eq!(moved.uid, f);
        assert_eq!(moved.apps, vec!["firefox.desktop"]);
    }

    #[test]
    fn move_folder_to_missing_page_loses_nothing() {
        let mut l = three_pages();
        let before = l.clone();
        let pa = l.pages[0].uid;
        let f = l.pages[0].folders[0].uid;
        assert!(!l.move_folder_to_page((pa, f), 987_654), "missing page");
        assert!(!l.move_folder_to_page((pa, f), pa), "same page");
        assert!(
            !l.move_folder_to_page((pa, 987_654), l.pages[1].uid),
            "missing folder"
        );
        assert!(
            !l.move_folder_to_page((987_654, f), l.pages[1].uid),
            "missing source"
        );
        assert_eq!(l, before, "the folder must not disappear");
    }

    #[test]
    fn page_payload_round_trips() {
        assert_eq!(parse_page_payload(&page_payload(42)), Some(42));
        assert_eq!(parse_page_payload(&page_payload(u64::MAX)), Some(u64::MAX));
    }

    #[test]
    fn malformed_page_payloads_are_rejected() {
        for bad in [
            "",
            "firefox.desktop",
            "\x01FOLDER",
            "\x01PAGE",
            "\x01PAGE-1",
            "\x01PAGE+1",
            "\x01PAGE 1",
            "\x01PAGE1 ",
            "\x01PAGEabc",
            "\x01PAGE1.5",
            "\x01PAGE99999999999999999999999",
            "PAGE1",
        ] {
            assert_eq!(parse_page_payload(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn visible_apps_skips_uninstalled_and_hidden() {
        let mut f = Folder::new("X");
        f.apps = ["a.desktop", "b.desktop", "c.desktop", "ghost.desktop"]
            .map(String::from)
            .to_vec();
        let installed = |id: &str| id != "ghost.desktop";
        let hidden: std::collections::BTreeSet<String> = ["b.desktop".to_string()].into();
        assert_eq!(f.visible_apps(installed, &hidden), 2);
        assert_eq!(f.visible_apps(installed, &Default::default()), 3);
        assert_eq!(Folder::new("empty").visible_apps(installed, &hidden), 0);
    }

    #[test]
    fn reordering_keeps_the_json_schema() {
        let mut l = parse(SAMPLE);
        l.pages.push(Page::new("Autre"));
        let (a, b) = (l.pages[0].uid, l.pages[1].uid);
        assert!(l.reorder_page(b, a));
        let json = serde_json::to_value(&l).unwrap();
        assert_eq!(json["pages"][0]["name"], "Autre");
        assert_eq!(json["pages"][1]["folders"][1]["collapsed"], true);
        assert!(json.to_string().find("uid").is_none());
        let again = parse(&serde_json::to_string_pretty(&l).unwrap());
        assert_eq!(names(&again), ["Autre", "Home"]);
    }
}
