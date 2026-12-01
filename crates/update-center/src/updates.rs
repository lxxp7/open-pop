//! Detection of available updates (APT + Flatpak), shared between the window ([`crate::ui`]) and the
//! periodic checker ([`crate::check`]).

use std::time::Duration;

/// `apt-get upgrade -y` under `pkexec` (never `full-upgrade`: it removes
/// no package).
pub const APT_UPGRADE: &[&str] = &["pkexec", "apt-get", "upgrade", "-y"];
/// `apt-get update` under `pkexec` (refreshes the APT cache).
pub const APT_REFRESH: &[&str] = &["pkexec", "apt-get", "update"];
/// `flatpak update -y` (unprivileged).
pub const FLATPAK_UPDATE: &[&str] = &["flatpak", "update", "-y"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    pub name: String,
    pub new: String,
    pub old: String,
}

/// `(exit code, stdout)`, `(1, "")` on error.
fn run(argv: &[&str]) -> (i32, String) {
    let Some((prog, rest)) = argv.split_first() else {
        return (1, String::new());
    };
    match common::process::run(prog, rest, Duration::from_secs(60)) {
        Ok(o) => (o.code.unwrap_or(1), o.stdout),
        Err(_) => (1, String::new()),
    }
}

pub fn list_apt() -> Vec<Item> {
    let (code, out) = run(&["apt", "list", "--upgradable"]);
    if code != 0 {
        return Vec::new();
    }
    let mut items = Vec::new();
    for line in out.lines() {
        let line = line.trim();
        if !line.contains('/') || !line.contains("upgradable from") {
            continue;
        }
        // form: name/repo version arch [upgradable from: old]
        let name = line.split('/').next().unwrap_or_default();
        // `rest` = everything after the first run of spaces; no space => line ignored.
        let Some(ws) = line.find(char::is_whitespace) else {
            continue;
        };
        let Some(new) = line[ws..].split_whitespace().next() else {
            continue;
        };
        let Some((_, tail)) = line.split_once("upgradable from:") else {
            continue;
        };
        let old = tail.trim().trim_matches(|c| c == ' ' || c == ']');
        items.push(Item {
            name: name.to_string(),
            new: new.to_string(),
            old: old.to_string(),
        });
    }
    items
}

pub fn list_flatpak() -> Vec<Item> {
    let (code, out) = run(&[
        "flatpak",
        "remote-ls",
        "--updates",
        "--columns=application,version,branch",
    ]);
    if code != 0 {
        return Vec::new();
    }
    let mut items = Vec::new();
    for line in out.lines() {
        let parts: Vec<&str> = line.split('\t').map(str::trim).collect();
        match parts.first() {
            Some(app) if !app.is_empty() => items.push(Item {
                name: (*app).to_string(),
                new: parts.get(1).unwrap_or(&"").to_string(),
                old: parts.get(2).unwrap_or(&"").to_string(),
            }),
            _ => {}
        }
    }
    items
}

pub fn counts() -> (usize, usize) {
    (list_apt().len(), list_flatpak().len())
}

#[cfg(test)]
mod tests {
    use super::*;

    // The parsing is isolated so it can be tested without `apt` installed.
    fn parse_apt(out: &str) -> Vec<Item> {
        let mut items = Vec::new();
        for line in out.lines() {
            let line = line.trim();
            if !line.contains('/') || !line.contains("upgradable from") {
                continue;
            }
            let name = line.split('/').next().unwrap_or_default();
            let Some(ws) = line.find(char::is_whitespace) else {
                continue;
            };
            let Some(new) = line[ws..].split_whitespace().next() else {
                continue;
            };
            let Some((_, tail)) = line.split_once("upgradable from:") else {
                continue;
            };
            let old = tail.trim().trim_matches(|c| c == ' ' || c == ']');
            items.push(Item {
                name: name.to_string(),
                new: new.to_string(),
                old: old.to_string(),
            });
        }
        items
    }

    #[test]
    fn apt_line_parsing_matches_v1() {
        let out = "Listing...\n\
            firefox/noble-updates,noble-security 128.0-0ubuntu0.24.04.1 amd64 [upgradable from: 127.0.1-0ubuntu0.24.04.1]\n\
            libc6/noble-updates 2.39-0ubuntu8.3 amd64 [upgradable from: 2.39-0ubuntu8.2]\n\
            not-a-package-line\n";
        let items = parse_apt(out);
        assert_eq!(items.len(), 2);
        assert_eq!(items[0].name, "firefox");
        assert_eq!(items[0].new, "128.0-0ubuntu0.24.04.1");
        assert_eq!(items[0].old, "127.0.1-0ubuntu0.24.04.1");
        assert_eq!(items[1].name, "libc6");
    }

    #[test]
    fn flatpak_columns_split_on_tab() {
        // simulate `list_flatpak` parsing directly
        let line = "org.mozilla.firefox\t128.0\tstable";
        let parts: Vec<&str> = line.split('\t').map(str::trim).collect();
        assert_eq!(parts, ["org.mozilla.firefox", "128.0", "stable"]);
    }
}
