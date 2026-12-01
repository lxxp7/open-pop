//! APT / Flatpak package search: command building, output parsing, install
//! plans.
//!
//! The pure part (here) is tested; the real call to `apt-cache` / `flatpak` is
//! made by [`run_search`], called **only from a worker thread** (never from the
//! GTK thread).

use std::io::{self, Read};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::filter::normalize;
use super::tree::{Cmd, SearchKind};

pub const MAX_RESULTS: usize = 50;
/// Minimum query length (avoids a huge `apt-cache search a`).
pub const MIN_QUERY: usize = 2;
pub const DEBOUNCE_MS: u32 = 250;

const TIMEOUT: Duration = Duration::from_secs(12);

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pkg {
    pub id: String,
    pub name: String,
    pub desc: String,
    pub remote: String,
}

/// Valid Debian package name: lowercase, digits, `+ - .`, starts with an
/// alphanumeric character (Debian Policy 5.6.7).
pub fn valid_apt_name(s: &str) -> bool {
    let mut chars = s.chars();
    match chars.next() {
        Some(c) if c.is_ascii_lowercase() || c.is_ascii_digit() => {}
        _ => return false,
    }
    s.len() >= 2
        && s.len() <= 128
        && s.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '+' | '-' | '.'))
}

/// Valid Flatpak application id: `[A-Za-z0-9_-]` segments separated by dots,
/// at least two segments.
pub fn valid_flatpak_id(s: &str) -> bool {
    if s.len() > 255 || !s.contains('.') || s.starts_with('-') {
        return false;
    }
    s.split('.').all(|seg| {
        !seg.is_empty()
            && seg
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    })
}

fn valid_remote(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.'))
}

/// Words of the APT query. `apt-cache search` treats them as regular
/// expressions: keep only safe characters (a lone `[` would make the command
/// fail). Accents are first reduced to their base letter ("editeur" instead of
/// dropping them).
pub fn apt_terms(query: &str) -> Vec<String> {
    normalize(query)
        .split_whitespace()
        .map(|w| {
            w.chars()
                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '+' | '-' | '.' | '_'))
                .collect::<String>()
        })
        .map(|w| w.trim_start_matches('-').to_string())
        .filter(|w| !w.is_empty())
        .collect()
}

pub fn search_cmd(kind: SearchKind, query: &str) -> Option<Cmd> {
    match kind {
        SearchKind::Apt => {
            let terms = apt_terms(query);
            let joined: usize = terms.iter().map(String::len).sum();
            if joined < MIN_QUERY {
                return None;
            }
            let mut argv = vec![
                "apt-cache".to_string(),
                "search".to_string(),
                "--".to_string(),
            ];
            argv.extend(terms);
            Some(argv)
        }
        SearchKind::Flatpak => {
            let q = query.trim().trim_start_matches('-').trim();
            if q.chars().count() < MIN_QUERY {
                return None;
            }
            Some(vec![
                "flatpak".into(),
                "search".into(),
                "--columns=application,name,description,remotes".into(),
                "--".into(),
                q.into(),
            ])
        }
    }
}

/// Parses the output of `apt-cache search` (`name - description`).
///
/// Ranking: exact name, then name prefix, then name containing the query, then
/// the rest (alphabetical order of `apt-cache`).
pub fn parse_apt(stdout: &str, query: &str) -> Vec<Pkg> {
    let q = normalize(query.trim());
    let mut pkgs: Vec<(u8, Pkg)> = stdout
        .lines()
        .filter_map(|line| {
            let (name, desc) = line.split_once(" - ")?;
            let name = name.trim();
            if !valid_apt_name(name) {
                return None;
            }
            let rank = if name == q {
                0
            } else if name.starts_with(&q) {
                1
            } else if name.contains(&q) {
                2
            } else {
                3
            };
            Some((
                rank,
                Pkg {
                    id: name.to_string(),
                    name: name.to_string(),
                    desc: desc.trim().to_string(),
                    remote: String::new(),
                },
            ))
        })
        .collect();
    pkgs.sort_by_key(|(rank, _)| *rank);
    pkgs.into_iter().take(MAX_RESULTS).map(|(_, p)| p).collect()
}

/// Parses the output of `flatpak search --columns=application,name,description,remotes`
/// (tab-separated columns).
///
/// Ranking like [`parse_apt`], on the **displayed name**: exact name, prefix,
/// substring, then the rest in `flatpak` order.
pub fn parse_flatpak(stdout: &str, query: &str) -> Vec<Pkg> {
    let q = query.trim().to_lowercase();
    let mut pkgs: Vec<(u8, Pkg)> = stdout
        .lines()
        .filter_map(|line| {
            let mut cols = line.split('\t');
            let id = cols.next()?.trim();
            if !valid_flatpak_id(id) {
                return None;
            }
            let name = cols.next().unwrap_or("").trim();
            let desc = cols.next().unwrap_or("").trim();
            let remote = cols
                .next()
                .unwrap_or("")
                .split(',')
                .next()
                .unwrap_or("")
                .trim();
            let shown = if name.is_empty() { id } else { name };
            let lower = shown.to_lowercase();
            let rank = if lower == q {
                0
            } else if lower.starts_with(&q) {
                1
            } else if lower.contains(&q) {
                2
            } else {
                3
            };
            Some((
                rank,
                Pkg {
                    id: id.to_string(),
                    name: shown.to_string(),
                    desc: desc.to_string(),
                    remote: if valid_remote(remote) {
                        remote.to_string()
                    } else {
                        String::new()
                    },
                },
            ))
        })
        .collect();
    pkgs.sort_by_key(|(rank, _)| *rank);
    pkgs.into_iter().take(MAX_RESULTS).map(|(_, p)| p).collect()
}

/// Install command for a result (ids revalidated: the command never contains
/// free text coming from the network).
pub fn install_cmd(kind: SearchKind, pkg: &Pkg) -> Option<Cmd> {
    match kind {
        SearchKind::Apt => valid_apt_name(&pkg.id).then(|| {
            vec![
                "pkexec".into(),
                "apt-get".into(),
                "install".into(),
                "-y".into(),
                pkg.id.clone(),
            ]
        }),
        SearchKind::Flatpak => {
            if !valid_flatpak_id(&pkg.id) {
                return None;
            }
            let mut argv: Cmd = vec!["flatpak".into(), "install".into(), "-y".into()];
            if valid_remote(&pkg.remote) {
                argv.push(pkg.remote.clone());
            }
            argv.push(pkg.id.clone());
            Some(argv)
        }
    }
}

/// Like `common::process::run` (maximum delay, streams read by dedicated
/// threads), but interruptible: as soon as `cancel` becomes `true`, **this**
/// child (the `Child` we own, so no reused PID and no `pkill`) is killed and
/// waited for, and `ErrorKind::Interrupted` is returned.
fn run_cancellable(
    program: &str,
    args: &[&str],
    timeout: Duration,
    cancel: &AtomicBool,
) -> io::Result<common::process::Output> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let mut out_pipe = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("tube stdout indisponible"))?;
    let mut err_pipe = child
        .stderr
        .take()
        .ok_or_else(|| io::Error::other("tube stderr indisponible"))?;
    let out_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = out_pipe.read_to_end(&mut buf);
        buf
    });
    let err_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = err_pipe.read_to_end(&mut buf);
        buf
    });

    let start = Instant::now();
    let mut timed_out = false;
    let mut cancelled = false;
    let status = loop {
        if let Some(status) = child.try_wait()? {
            break Some(status);
        }
        if cancel.load(Ordering::Relaxed) {
            cancelled = true;
        } else if start.elapsed() >= timeout {
            timed_out = true;
        } else {
            std::thread::sleep(Duration::from_millis(15));
            continue;
        }
        let _ = child.kill();
        let _ = child.wait();
        break None;
    };
    let stdout = out_reader.join().unwrap_or_default();
    let stderr = err_reader.join().unwrap_or_default();
    if cancelled {
        return Err(io::Error::new(
            io::ErrorKind::Interrupted,
            "search cancelled",
        ));
    }
    Ok(common::process::Output {
        code: status.and_then(|s| s.code()),
        timed_out,
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
    })
}

/// Runs the search and parses the result. **Blocking**: call from a worker
/// thread. If `cancel` becomes `true` (menu closed, query replaced), the
/// `apt-cache` / `flatpak` process is killed.
pub fn run_search(kind: SearchKind, query: &str, cancel: &AtomicBool) -> Result<Vec<Pkg>, String> {
    let Some(argv) = search_cmd(kind, query) else {
        return Ok(Vec::new());
    };
    let args: Vec<&str> = argv[1..].iter().map(String::as_str).collect();
    let out = run_cancellable(&argv[0], &args, TIMEOUT, cancel).map_err(|e| e.to_string())?;
    if out.timed_out {
        return Err(out.error_message());
    }
    // `apt-cache` returns 0 even with no result; `flatpak search` returns 1 when
    // nothing matches: only the output counts.
    Ok(match kind {
        SearchKind::Apt => parse_apt(&out.stdout, query),
        SearchKind::Flatpak => parse_flatpak(&out.stdout, query),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cancelling_kills_the_child_promptly() {
        use std::sync::Arc;
        let cancel = Arc::new(AtomicBool::new(false));
        let flag = cancel.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            flag.store(true, Ordering::Relaxed);
        });
        let start = Instant::now();
        let err = run_cancellable("sleep", &["30"], Duration::from_secs(60), &cancel).unwrap_err();
        assert_eq!(err.kind(), io::ErrorKind::Interrupted);
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "killed without waiting"
        );
        t.join().unwrap();
    }

    #[test]
    fn uncancelled_run_captures_output_and_timeout_still_applies() {
        let cancel = AtomicBool::new(false);
        let o = run_cancellable("printf", &["a%sb", "-"], Duration::from_secs(5), &cancel).unwrap();
        assert!(o.ok());
        assert_eq!(o.stdout, "a-b");
        let o = run_cancellable("sleep", &["10"], Duration::from_millis(100), &cancel).unwrap();
        assert!(o.timed_out);
        let already = AtomicBool::new(true);
        assert!(run_cancellable("sleep", &["10"], Duration::from_secs(5), &already).is_err());
    }

    #[test]
    fn apt_names_follow_debian_policy() {
        assert!(valid_apt_name("firefox"));
        assert!(valid_apt_name("libstdc++6"));
        assert!(valid_apt_name("python3.12-dev"));
        assert!(!valid_apt_name("Firefox"));
        assert!(!valid_apt_name("-rf"));
        assert!(!valid_apt_name("a"));
        assert!(!valid_apt_name("foo bar"));
        assert!(!valid_apt_name("foo;rm"));
        assert!(!valid_apt_name(""));
    }

    #[test]
    fn flatpak_ids_are_reverse_dns() {
        assert!(valid_flatpak_id("org.mozilla.firefox"));
        assert!(valid_flatpak_id("io.github.kolunmi.Bazaar"));
        assert!(valid_flatpak_id("com.github.rkoesters.xkcd-gtk"));
        assert!(!valid_flatpak_id("firefox"));
        assert!(!valid_flatpak_id("org..x"));
        assert!(!valid_flatpak_id("org.x y"));
        assert!(!valid_flatpak_id("-o.x"));
        assert!(!valid_flatpak_id("a.b;c"));
    }

    #[test]
    fn apt_terms_drop_regex_metacharacters_and_option_dashes() {
        assert_eq!(apt_terms("fire[fox"), vec!["firefox"]);
        assert_eq!(apt_terms("  vlc   --help "), vec!["vlc", "help"]);
        assert_eq!(apt_terms("g++ lib.so"), vec!["g++", "lib.so"]);
        assert!(apt_terms("[]()").is_empty());
    }

    #[test]
    fn apt_terms_fold_accents_instead_of_dropping_them() {
        assert_eq!(apt_terms("\u{e9}diteur"), vec!["editeur"]);
        assert_eq!(
            apt_terms("\u{c9}diteur  Vid\u{e9}o"),
            vec!["editeur", "video"]
        );
        assert_eq!(apt_terms("c\u{153}ur \u{e7}a"), vec!["coeur", "ca"]);
        assert_eq!(apt_terms("日本 vlc"), vec!["vlc"]);
    }

    #[test]
    fn search_commands_are_guarded() {
        assert_eq!(search_cmd(SearchKind::Apt, "x"), None);
        assert_eq!(search_cmd(SearchKind::Apt, " "), None);
        assert_eq!(
            search_cmd(SearchKind::Apt, "vlc media"),
            Some(vec![
                "apt-cache".into(),
                "search".into(),
                "--".into(),
                "vlc".into(),
                "media".into()
            ])
        );
        let fp = search_cmd(SearchKind::Flatpak, "--user steam").unwrap();
        assert_eq!(fp.last().unwrap(), "user steam", "leading dashes removed");
        assert_eq!(fp[fp.len() - 2], "--");
        assert_eq!(search_cmd(SearchKind::Flatpak, "a"), None);
    }

    #[test]
    fn apt_output_is_parsed_and_ranked() {
        let out = "firefox-locale-fr - Mozilla Firefox - French language pack\n\
                   firefox - Safe and easy web browser from Mozilla\n\
                   xul-ext-firefox-sync - sync\n\
                   invalid line without separator\n\
                   Bad_Name - rejected\n";
        let pkgs = parse_apt(out, "firefox");
        let ids: Vec<&str> = pkgs.iter().map(|p| p.id.as_str()).collect();
        assert_eq!(
            ids,
            vec!["firefox", "firefox-locale-fr", "xul-ext-firefox-sync"]
        );
        assert_eq!(pkgs[0].desc, "Safe and easy web browser from Mozilla");
        assert_eq!(
            pkgs[1].desc, "Mozilla Firefox - French language pack",
            "only the first ' - ' separates"
        );
    }

    #[test]
    fn apt_ranking_ignores_accents_in_the_query() {
        let out = "xeditor - x\neditor-pro - y\nediteur - z\n";
        let pkgs = parse_apt(out, "\u{c9}diteur");
        assert_eq!(pkgs[0].id, "editeur", "exact name first");
    }

    #[test]
    fn apt_results_are_capped() {
        let out: String = (0..200).map(|i| format!("pkg{i} - d\n")).collect();
        assert_eq!(parse_apt(&out, "pkg").len(), MAX_RESULTS);
    }

    #[test]
    fn flatpak_output_is_parsed() {
        let out = "org.mozilla.firefox\tFirefox\tFast, Private & Safe Web Browser\tflathub\n\
                   dev.qwery.AddWater\tAdd Water\tKeep Firefox in fashion\tflathub,cosmic\n\
                   Aucune correspondance\n\
                   x\ty\n";
        let pkgs = parse_flatpak(out, "firefox");
        assert_eq!(pkgs.len(), 2);
        assert_eq!(pkgs[0].name, "Firefox");
        assert_eq!(pkgs[0].remote, "flathub");
        assert_eq!(pkgs[1].remote, "flathub", "first remote only");
        let swapped = "dev.qwery.AddWater\tAdd Water\tx\tflathub\n\
                       org.mozilla.firefox\tFirefox\ty\tflathub\n";
        assert_eq!(
            parse_flatpak(swapped, "FIREFOX")[0].id,
            "org.mozilla.firefox"
        );
    }

    #[test]
    fn install_commands_are_built_from_validated_ids_only() {
        let apt = Pkg {
            id: "vlc".into(),
            name: "vlc".into(),
            desc: String::new(),
            remote: String::new(),
        };
        assert_eq!(
            install_cmd(SearchKind::Apt, &apt).unwrap(),
            vec!["pkexec", "apt-get", "install", "-y", "vlc"]
        );
        let fp = Pkg {
            id: "org.videolan.VLC".into(),
            name: "VLC".into(),
            desc: String::new(),
            remote: "flathub".into(),
        };
        assert_eq!(
            install_cmd(SearchKind::Flatpak, &fp).unwrap(),
            vec!["flatpak", "install", "-y", "flathub", "org.videolan.VLC"]
        );
        let bad = Pkg {
            id: "vlc; reboot".into(),
            ..apt.clone()
        };
        assert!(install_cmd(SearchKind::Apt, &bad).is_none());
        let bad_remote = Pkg {
            remote: "x y".into(),
            ..fp.clone()
        };
        // Dubious remote: leave it out rather than pass it on.
        assert_eq!(
            install_cmd(SearchKind::Flatpak, &bad_remote).unwrap(),
            vec!["flatpak", "install", "-y", "org.videolan.VLC"]
        );
    }
}
