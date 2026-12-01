//! Add / remove the organizer button in the COSMIC top bar.
//!
//! Tolerant textual edit of the panel RON `plugins_wings` (never rewritten
//! whole); `.bak` backup on first add; reversible.
//!
//! ```text
//! cosmic-app-organizer panel add | remove | status
//! ```

use std::path::PathBuf;

pub const APPLET_ID: &str = "com.github.cosmicapporganizer.rs.PanelButton";
const NATIVE_ID: &str = "CosmicPanelAppButton";

pub fn wing_file() -> PathBuf {
    common::xdg::config_home()
        .join("cosmic")
        .join("com.system76.CosmicPanel.Panel")
        .join("v1")
        .join("plugins_wings")
}

/// Returns the new content, or `None` if the structure is unexpected.
fn insert(text: &str) -> Option<String> {
    let lines: Vec<&str> = text.split_inclusive('\n').collect();

    let mut out = String::with_capacity(text.len() + 64);
    let mut inserted = false;
    for line in &lines {
        out.push_str(line);
        if !inserted && line.contains(NATIVE_ID) {
            let indent: String = line.chars().take_while(|c| c.is_whitespace()).collect();
            out.push_str(&format!("{indent}\"{APPLET_ID}\",\n"));
            inserted = true;
        }
    }
    if inserted {
        return Some(out);
    }

    let mut out = String::with_capacity(text.len() + 64);
    let mut inserted = false;
    for line in &lines {
        out.push_str(line);
        if !inserted && line.contains("Some((") && line.contains('[') {
            out.push_str(&format!("    \"{APPLET_ID}\",\n"));
            inserted = true;
        }
    }
    inserted.then_some(out)
}

fn backup(path: &std::path::Path) -> std::io::Result<bool> {
    let bak = path.with_extension("bak");
    // `with_extension` would turn `plugins_wings` into `plugins.bak`.
    let bak = match path.file_name() {
        Some(name) => {
            let mut n = name.to_os_string();
            n.push(".bak");
            path.with_file_name(n)
        }
        None => bak,
    };
    if bak.exists() {
        return Ok(false);
    }
    std::fs::copy(path, &bak)?;
    Ok(true)
}

pub fn add() -> i32 {
    let path = wing_file();
    if !path.exists() {
        eprintln!("!! Config file not found:\n   {}", path.display());
        return 1;
    }
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("!! Cannot read: {e}");
            return 1;
        }
    };
    if text.contains(APPLET_ID) {
        println!("✓ Already in the top bar, nothing to do.");
        return 0;
    }
    match backup(&path) {
        Ok(true) => println!("✓ Backup created: {}.bak", path.display()),
        Ok(false) => {}
        Err(e) => {
            eprintln!("!! Cannot back up: {e}");
            return 1;
        }
    }
    let Some(new_text) = insert(&text) else {
        eprintln!("!! Unexpected structure, file left unchanged.");
        return 1;
    };
    if let Err(e) = std::fs::write(&path, new_text) {
        eprintln!("!! Cannot write: {e}");
        return 1;
    }
    println!("✓ Button added to the top bar.");
    println!("→ Apply the change:  pkill cosmic-panel   (it restarts by itself)");
    println!("  … or log out and back in.");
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
        Err(e) => {
            eprintln!("!! Cannot read: {e}");
            return 1;
        }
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
    println!("✓ Button removed from the top bar.");
    println!("→ Applique :  pkill cosmic-panel");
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
    fn inserts_after_native_button_keeping_indent() {
        let src = "(\n    Some(([\n        \"CosmicPanelAppButton\",\n    ]), None)\n)\n";
        let out = insert(src).unwrap();
        assert!(out.contains(&format!("        \"{APPLET_ID}\",\n")));
        let native = out.find("CosmicPanelAppButton").unwrap();
        let ours = out.find(APPLET_ID).unwrap();
        assert!(native < ours);
    }

    #[test]
    fn falls_back_to_first_list_opening() {
        let src = "(\n    Some(([\n        \"Autre\",\n    ]), None)\n)\n";
        let out = insert(src).unwrap();
        assert!(out.contains(&format!("    \"{APPLET_ID}\",\n")));
    }

    #[test]
    fn unexpected_structure_is_refused() {
        assert!(insert("nothing at all\n").is_none());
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
}
