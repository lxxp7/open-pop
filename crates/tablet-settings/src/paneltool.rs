//! "Tablet mode" button in the COSMIC top bar: `panel add | remove | status`. RON editing is
//! `common::panel`; the identifier is `….rs.PanelButton`; the matching `.desktop` launches this application.

use common::panel::{self, Added, Removed};

pub const APPLET_ID: &str = "com.github.cosmictabletmode.rs.PanelButton";

pub fn add() -> i32 {
    let file = panel::wing_file();
    match panel::add(&file, APPLET_ID) {
        Ok(Added::AlreadyThere) => {
            println!("✓ Already in the top bar.");
            0
        }
        Ok(Added::Done { backup }) => {
            if let Some(b) = backup {
                println!("✓ Backup created: {}", b.display());
            }
            println!("✓ Button added to the top bar.");
            println!("→ Apply:  pkill cosmic-panel   (it restarts by itself)");
            0
        }
        Err(e) => {
            eprintln!("!! {e}");
            1
        }
    }
}

pub fn remove() -> i32 {
    match panel::remove(&panel::wing_file(), APPLET_ID) {
        Ok(Removed::NoConfig) => {
            println!("Nothing to do (config missing).");
            0
        }
        Ok(Removed::NotThere) => {
            println!("The button was not present.");
            0
        }
        Ok(Removed::Done) => {
            println!("✓ Button removed. Apply:  pkill cosmic-panel");
            0
        }
        Err(e) => {
            eprintln!("!! {e}");
            1
        }
    }
}

pub fn status() -> i32 {
    println!(
        "{}",
        if panel::is_present(&panel::wing_file(), APPLET_ID) {
            "present"
        } else {
            "absent"
        }
    );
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
    fn the_applet_id_matches_the_shipped_launcher() {
        // The panel looks for `<id>.desktop`: the shipped launcher bears that name.
        let desktop = format!("{APPLET_ID}.desktop");
        let dist = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../tabletd/dist");
        let text = std::fs::read_to_string(dist.join(&desktop)).expect("button launcher");
        assert!(text.contains("X-CosmicApplet=true"));
        assert!(
            text.contains("cosmic-panel-button com.github.cosmictabletmode.rs\n"),
            "the button must open the Rust application"
        );
    }
}
