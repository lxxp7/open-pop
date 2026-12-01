//! Add/remove the "Update center" button in the COSMIC top bar: tolerant **textual** edit of the RON
//! `~/.config/cosmic/com.system76.CosmicPanel.Panel/v1/plugins_wings`, `.bak` backup on first add, reversible
//! via `remove`. Inserted in the **2nd list** (right wing), right after the `], [` marker. The applet id is
//! `com.github.cosmicupdatecenter.rs.PanelButton`.
//!
//! ```text
//! cosmic-update-center panel add | remove | status
//! ```

use std::path::{Path, PathBuf};

pub const APPLET_ID: &str = "com.github.cosmicupdatecenter.rs.PanelButton";

pub fn wing_file() -> PathBuf {
    common::xdg::config_home()
        .join("cosmic")
        .join("com.system76.CosmicPanel.Panel")
        .join("v1")
        .join("plugins_wings")
}

fn backup_path(path: &Path) -> PathBuf {
    match path.file_name() {
        Some(name) => {
            let mut n = name.to_os_string();
            n.push(".bak");
            path.with_file_name(n)
        }
        None => path.with_extension("bak"),
    }
}

fn backup(path: &Path) -> std::io::Result<bool> {
    let bak = backup_path(path);
    if bak.exists() {
        return Ok(false);
    }
    std::fs::copy(path, &bak)?;
    Ok(true)
}

/// Inserts `APPLET_ID` right after the first `], [` (start of the 2nd list).
/// `None` if the marker is missing.
fn insert(text: &str) -> Option<String> {
    let idx = text.find("], [")?;
    let at = idx + "], [".len();
    let mut out = String::with_capacity(text.len() + APPLET_ID.len() + 8);
    out.push_str(&text[..at]);
    out.push_str(&format!("\n    \"{APPLET_ID}\","));
    out.push_str(&text[at..]);
    Some(out)
}

/// Reports a failed read of the panel config and returns the exit code.
fn read_failed(e: &std::io::Error) -> i32 {
    eprintln!("!! Could not read: {e}");
    1
}

pub fn add() -> i32 {
    let path = wing_file();
    if !path.exists() {
        eprintln!("!! Config not found:\n   {}", path.display());
        return 1;
    }
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) => return read_failed(&e),
    };
    if text.contains(APPLET_ID) {
        println!("✓ Already in the top bar.");
        return 0;
    }
    match backup(&path) {
        Ok(true) => println!("✓ Backup created: {}", backup_path(&path).display()),
        Ok(false) => {}
        Err(e) => {
            eprintln!("!! Could not back up: {e}");
            return 1;
        }
    }
    let Some(new_text) = insert(&text) else {
        eprintln!("!! Unexpected structure, file not modified.");
        return 1;
    };
    if let Err(e) = std::fs::write(&path, new_text) {
        eprintln!("!! Cannot write: {e}");
        return 1;
    }
    println!("✓ Button added to the top bar.");
    println!("→ Apply:  pkill cosmic-panel   (it restarts by itself)");
    0
}

pub fn remove() -> i32 {
    let path = wing_file();
    if !path.exists() {
        println!("Nothing to do (config missing).");
        return 0;
    }
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) => return read_failed(&e),
    };
    let kept: String = text
        .split_inclusive('\n')
        .filter(|l| !l.contains(APPLET_ID))
        .collect();
    if kept.len() == text.len() {
        println!("The button was not present.");
        return 0;
    }
    if let Err(e) = std::fs::write(&path, kept) {
        eprintln!("!! Cannot write: {e}");
        return 1;
    }
    println!("✓ Button removed. Apply:  pkill cosmic-panel");
    0
}

pub fn is_present() -> bool {
    std::fs::read_to_string(wing_file())
        .map(|t| t.contains(APPLET_ID))
        .unwrap_or(false)
}

pub fn status() -> i32 {
    println!("{}", if is_present() { "present" } else { "absent" });
    0
}

pub fn cli(args: &[String]) -> i32 {
    match args.first().map(String::as_str) {
        Some("add") => add(),
        Some("remove") => remove(),
        _ => status(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inserts_after_second_list_opening() {
        let src = "(wings: Some(([\n  \"a\",\n], [\n  \"b\",\n])))\n";
        let out = insert(src).unwrap();
        assert!(out.contains(&format!("], [\n    \"{APPLET_ID}\",")));
        // the 1st list is not touched
        assert!(out.starts_with("(wings: Some(([\n  \"a\",\n"));
    }

    #[test]
    fn unexpected_structure_is_refused() {
        assert!(insert("no second list here\n").is_none());
    }

    #[test]
    fn remove_drops_only_our_line() {
        let src = format!("a\n    \"{APPLET_ID}\",\nb\n");
        let kept: String = src
            .split_inclusive('\n')
            .filter(|l| !l.contains(APPLET_ID))
            .collect();
        assert_eq!(kept, "a\nb\n");
    }

    #[test]
    fn backup_name_keeps_original() {
        assert_eq!(
            backup_path(Path::new("/x/plugins_wings")),
            Path::new("/x/plugins_wings.bak")
        );
    }
}
