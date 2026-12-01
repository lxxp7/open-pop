//! Self-update from the GitHub repo: version read from `crates/organizer/Cargo.toml`,
//! install replays `dist/install.sh`. HTTP goes through `curl` (then `gh` for a
//! private repo) to avoid pulling a TLS stack into this binary.

use std::path::{Path, PathBuf};
use std::time::Duration;

use common::repo::REPO_SLUG as REPO;
const BRANCH: &str = "main";
const SUBDIR: &str = "crates/organizer";
const TIMEOUT: Duration = Duration::from_secs(15);
const LONG_TIMEOUT: Duration = Duration::from_secs(180);

fn raw_manifest_url() -> String {
    format!("https://raw.githubusercontent.com/{REPO}/{BRANCH}/{SUBDIR}/Cargo.toml")
}

fn tarball_url() -> String {
    format!("https://github.com/{REPO}/archive/refs/heads/{BRANCH}.tar.gz")
}

pub fn local_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

fn have(program: &str) -> bool {
    common::process::run("sh", &["-c", &format!("command -v {program}")], TIMEOUT)
        .map(|o| o.ok())
        .unwrap_or(false)
}

/// Extracts `version = "x.y.z"` from the `[package]` section of a `Cargo.toml`
/// (ignores `version.workspace = true` and the following sections).
fn parse_manifest_version(text: &str) -> Option<String> {
    let mut in_package = false;
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('[') {
            in_package = line == "[package]";
            continue;
        }
        if !in_package {
            continue;
        }
        let Some(rest) = line.strip_prefix("version") else {
            continue;
        };
        let rest = rest.trim_start();
        let Some(rest) = rest.strip_prefix('=') else {
            continue;
        };
        let rest = rest.trim();
        let value = rest.strip_prefix('"')?;
        let end = value.find('"')?;
        return Some(value[..end].to_string());
    }
    None
}

fn fetch_text(url: &str) -> Option<String> {
    if have("curl") {
        if let Ok(out) = common::process::run(
            "curl",
            &[
                "-fsSL",
                "--max-time",
                "15",
                "-A",
                "cosmic-app-organizer-updater",
                url,
            ],
            TIMEOUT,
        ) {
            if out.ok() && !out.stdout.trim().is_empty() {
                return Some(out.stdout);
            }
        }
    }
    // Private repo: go through the authenticated gh CLI.
    if have("gh") {
        let path = format!("repos/{REPO}/contents/{SUBDIR}/Cargo.toml?ref={BRANCH}");
        if let Ok(out) = common::process::run(
            "gh",
            &["api", &path, "-H", "Accept: application/vnd.github.raw"],
            TIMEOUT,
        ) {
            if out.ok() && !out.stdout.trim().is_empty() {
                return Some(out.stdout);
            }
        }
    }
    None
}

pub fn remote_version() -> Option<String> {
    parse_manifest_version(&fetch_text(&raw_manifest_url())?)
}

fn version_tuple(v: &str) -> [u64; 3] {
    let mut parts = [0u64; 3];
    for (i, chunk) in v.split('.').take(3).enumerate() {
        let digits: String = chunk.chars().filter(char::is_ascii_digit).collect();
        parts[i] = digits.parse().unwrap_or(0);
    }
    parts
}

pub fn is_newer(remote: &str, local: &str) -> bool {
    version_tuple(remote) > version_tuple(local)
}

fn mkdtemp() -> std::io::Result<PathBuf> {
    let base = std::env::temp_dir().join(format!(
        "cosmic-organizer-update-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&base)?;
    Ok(base)
}

fn download_tarball(dest: &Path) -> Result<(), String> {
    if have("curl") {
        let dest_s = dest.to_string_lossy().into_owned();
        if let Ok(out) = common::process::run(
            "curl",
            &[
                "-fsSL",
                "--max-time",
                "120",
                "-A",
                "cosmic-app-organizer-updater",
                "-o",
                &dest_s,
                &tarball_url(),
            ],
            LONG_TIMEOUT,
        ) {
            if out.ok() {
                return Ok(());
            }
        }
    }
    if !have("gh") {
        return Err("repo unreachable: install GitHub CLI \
                    (sudo apt install gh) then run `gh auth login`"
            .to_string());
    }
    // `gh api` writes to stdout: redirect via sh to avoid loading
    // the whole archive into memory.
    let cmd = format!(
        "gh api repos/{REPO}/tarball/{BRANCH} > {}",
        shell_quote(&dest.to_string_lossy())
    );
    let out = common::process::run("sh", &["-c", &cmd], LONG_TIMEOUT).map_err(|e| e.to_string())?;
    if out.ok() {
        Ok(())
    } else {
        Err(out.error_message())
    }
}

fn shell_quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// True if a tarball member is unsafe: absolute path or containing `..`.
fn is_unsafe_member(name: &str) -> bool {
    let name = name.trim_end_matches('\n');
    name.starts_with('/') || name.contains("..")
}

pub fn download_and_install(log: &mut dyn FnMut(&str)) -> (bool, String) {
    let tmp = match mkdtemp() {
        Ok(t) => t,
        Err(e) => return (false, e.to_string()),
    };
    let result = (|| {
        let archive = tmp.join("src.tar.gz");
        log(&format!("Downloading {}\n", tarball_url()));
        download_tarball(&archive)?;

        // Reject path traversal before extraction.
        log("Checking the archive…\n");
        let listing =
            common::process::run("tar", &["-tzf", &archive.to_string_lossy()], LONG_TIMEOUT)
                .map_err(|e| e.to_string())?;
        if !listing.ok() {
            return Err(listing.error_message());
        }
        if let Some(bad) = listing.stdout.lines().find(|m| is_unsafe_member(m)) {
            return Err(format!("archive rejected: suspicious member \"{bad}\""));
        }

        log("Extraction…\n");
        let out = common::process::run(
            "tar",
            &[
                "-xzf",
                &archive.to_string_lossy(),
                "-C",
                &tmp.to_string_lossy(),
                // Do not replay owners / permissions from the archive.
                "--no-same-owner",
                "--no-same-permissions",
            ],
            LONG_TIMEOUT,
        )
        .map_err(|e| e.to_string())?;
        if !out.ok() {
            return Err(out.error_message());
        }

        let root = std::fs::read_dir(&tmp)
            .map_err(|e| e.to_string())?
            .flatten()
            .find(|e| e.path().is_dir())
            .map(|e| e.path())
            .ok_or_else(|| "empty archive".to_string())?;
        let installer = root.join(SUBDIR).join("dist").join("install.sh");
        if !installer.exists() {
            return Err("install.sh not found in the archive".to_string());
        }

        log("Installation…\n");
        let dir = installer.parent().unwrap_or(&root).to_path_buf();
        let cmd = format!(
            "cd {} && bash {}",
            shell_quote(&dir.to_string_lossy()),
            shell_quote(&installer.to_string_lossy())
        );
        let out =
            common::process::run("sh", &["-c", &cmd], LONG_TIMEOUT).map_err(|e| e.to_string())?;
        log(&out.stdout);
        log(&out.stderr);
        if !out.ok() {
            return Err("install.sh failed".to_string());
        }
        Ok("Update installed".to_string())
    })();
    let _ = std::fs::remove_dir_all(&tmp);
    match result {
        Ok(msg) => (true, msg),
        Err(msg) => (false, msg),
    }
}

pub fn cli(args: &[String]) -> i32 {
    let cmd = args.first().map(String::as_str).unwrap_or("check");
    let local = local_version();
    let remote = remote_version();
    println!("locale   : {local}");
    println!(
        "distante : {}",
        remote
            .clone()
            .unwrap_or_else(|| "unavailable (network?)".into())
    );
    let Some(remote) = remote else { return 1 };
    if !is_newer(&remote, local) {
        println!("=> up to date");
        return 0;
    }
    println!("=> update available");
    if cmd == "update" {
        let (ok, msg) = download_and_install(&mut |t| print!("{t}"));
        println!("{msg}");
        return i32::from(!ok);
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_package_version_only() {
        let toml = "[package]\nname = \"x\"\nversion = \"1.3.1\"\n\n\
                    [dependencies]\nversion = \"9.9.9\"\n";
        assert_eq!(parse_manifest_version(toml).as_deref(), Some("1.3.1"));
    }

    #[test]
    fn ignores_inherited_version() {
        let toml = "[package]\nversion.workspace = true\n";
        assert_eq!(parse_manifest_version(toml), None);
    }

    #[test]
    fn semantic_comparison() {
        assert!(is_newer("1.3.2", "1.3.1"));
        assert!(is_newer("1.4.0", "1.3.9"));
        assert!(!is_newer("1.3.1", "1.3.1"));
        assert!(!is_newer("1.3.0", "1.3.1"));
        assert!(is_newer("1.3.2rc1", "1.3.1"));
        assert_eq!(version_tuple("2"), [2, 0, 0]);
    }

    #[test]
    fn shell_quoting_survives_quotes() {
        assert_eq!(shell_quote("a'b"), r"'a'\''b'");
    }

    #[test]
    fn rejects_path_traversal_members() {
        assert!(is_unsafe_member("/etc/passwd"));
        assert!(is_unsafe_member("open-pop-main/../evil"));
        assert!(is_unsafe_member("../evil"));
        assert!(!is_unsafe_member(
            "open-pop-main/crates/organizer/dist/install.sh"
        ));
        assert!(!is_unsafe_member("open-pop-main/"));
    }
}
