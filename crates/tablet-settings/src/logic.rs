//! UI rules without GTK: proposed transforms, left/right swap, daemon state (read from `/proc`) and state text.

use std::path::Path;
use tabletd::config::Config;

/// Manual-rotation buttons: `(label, cosmic-randr transform)`.
pub const MANUAL: [(&str, &str); 4] = [
    ("Normal", "normal"),
    ("Left", "rotate90"),
    ("Upside down", "rotate180"),
    ("Right", "rotate270"),
];

/// "Swap left/right": exchanges the transforms of `left-up` and
/// `right-up` (`rotate90` <-> `rotate270` with the default mapping). A missing
/// key stays missing: no value is invented.
pub fn swap_left_right(cfg: &mut Config) {
    let left = cfg.mapping.remove("left-up");
    let right = cfg.mapping.remove("right-up");
    if let Some(v) = right {
        cfg.mapping.insert("left-up".into(), v);
    }
    if let Some(v) = left {
        cfg.mapping.insert("right-up".into(), v);
    }
}

pub fn osk_configured(cfg: &Config, installed: Option<&Path>) -> bool {
    tabletd::osk::resolve_command(&cfg.osk_command, installed).is_some()
}

pub const SHOW_CHOICES: [(&str, &str); 3] = [
    ("tablet", "In tablet mode only"),
    ("always", "Always"),
    ("never", "Never (button only)"),
];

pub const LAYOUT_CHOICES: [(&str, &str); 10] = [
    ("auto", "Automatic (COSMIC's own)"),
    ("fr:azerty", "French (AZERTY)"),
    ("us", "English US (QWERTY)"),
    ("gb", "English UK"),
    ("de", "German"),
    ("es", "Spanish"),
    ("it", "Italian"),
    ("be", "Belgian"),
    ("ch:fr", "Swiss French"),
    ("ca:fr", "Canadian French"),
];

/// Position of `key` in `choices`; `None` for a hand-written value
/// (it is not replaced until the user chooses).
pub fn choice_index(choices: &[(&str, &str)], key: &str) -> Option<u32> {
    choices
        .iter()
        .position(|(k, _)| *k == key)
        .map(|i| i as u32)
}

/// Is the rotation daemon (`cosmic-tabletd`) running? Read from `<proc>/<pid>/comm`: no command is spawned.
pub fn daemon_running(proc_root: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(proc_root) else {
        return false;
    };
    entries.flatten().any(|e| {
        let name = e.file_name();
        if !name.to_string_lossy().bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        let dir = e.path();
        std::fs::read_to_string(dir.join("comm")).is_ok_and(|c| c.trim() == "cosmic-tabletd")
    })
}

pub fn display_text(output: Option<&str>, transform: Option<&str>) -> String {
    format!("{} ({})", output.unwrap_or("?"), transform.unwrap_or("?"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_cover_the_config_values() {
        let cfg = Config::default();
        assert_eq!(choice_index(&SHOW_CHOICES, &cfg.osk_show), Some(0));
        assert_eq!(choice_index(&LAYOUT_CHOICES, &cfg.osk_layout), Some(0));
        assert_eq!(choice_index(&LAYOUT_CHOICES, "bepo"), None);
        for (key, _) in tabletd::config::OSK_SHOW.iter().map(|k| (*k, ())) {
            assert!(choice_index(&SHOW_CHOICES, key).is_some(), "{key}");
        }
    }

    #[test]
    fn swap_exchanges_the_two_sideways_orientations() {
        let mut cfg = Config::default();
        swap_left_right(&mut cfg);
        assert_eq!(cfg.transform_for("left-up"), Some("rotate270"));
        assert_eq!(cfg.transform_for("right-up"), Some("rotate90"));
        assert_eq!(
            cfg.transform_for("normal"),
            Some("normal"),
            "the rest does not move"
        );
        swap_left_right(&mut cfg);
        assert_eq!(
            cfg.mapping,
            tabletd::config::default_mapping(),
            "twice: back to start"
        );
    }

    #[test]
    fn swap_does_not_invent_a_missing_side() {
        let mut cfg = Config::default();
        cfg.mapping.remove("right-up");
        swap_left_right(&mut cfg);
        assert_eq!(cfg.transform_for("right-up"), Some("rotate90"));
        assert_eq!(cfg.transform_for("left-up"), None);
    }

    #[test]
    fn manual_buttons_cover_the_four_transforms_once() {
        let mut t: Vec<&str> = MANUAL.iter().map(|m| m.1).collect();
        t.sort_unstable();
        assert_eq!(t, ["normal", "rotate180", "rotate270", "rotate90"]);
    }

    #[test]
    fn a_blank_command_is_not_a_keyboard() {
        let mut cfg = Config::default();
        assert!(!osk_configured(&cfg, None));
        cfg.osk_command = "   ".into();
        assert!(!osk_configured(&cfg, None));
        // `pop-osk` installed: usable even without a typed command.
        assert!(osk_configured(&cfg, Some(Path::new("/x/pop-osk"))));
        cfg.osk_command = "onboard".into();
        assert!(osk_configured(&cfg, None));
    }

    #[test]
    fn daemon_detection_reads_a_proc_tree() {
        let dir = tempfile::tempdir().unwrap();
        let proc = dir.path();
        let mk = |pid: &str, comm: &str, cmdline: &[u8]| {
            let d = proc.join(pid);
            std::fs::create_dir_all(&d).unwrap();
            std::fs::write(d.join("comm"), format!("{comm}\n")).unwrap();
            std::fs::write(d.join("cmdline"), cmdline).unwrap();
        };
        assert!(!daemon_running(proc));
        mk("10", "bash", b"bash\0");
        std::fs::create_dir_all(proc.join("self")).unwrap(); // not a pid
        assert!(!daemon_running(proc));
        mk("12", "cosmic-tabletd", b"/x/cosmic-tabletd\0");
        assert!(daemon_running(proc), "Rust daemon");
        assert!(!daemon_running(&proc.join("absent")));
    }

    #[test]
    fn display_text_marks_unknowns() {
        assert_eq!(
            display_text(Some("eDP-1"), Some("normal")),
            "eDP-1 (normal)"
        );
        assert_eq!(display_text(None, None), "? (?)");
    }
}
