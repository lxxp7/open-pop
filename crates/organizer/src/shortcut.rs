//! Remap COSMIC's lone **Super** key to launch the organizer, and `Super+space` (`menu-*`)
//! to the system menu (`cosmic-app-organizer --menu`).
//!
//! Tolerant textual edit of the RON `~/.config/cosmic/com.system76.CosmicSettings.Shortcuts/v1/custom`;
//! `.bak` backup on first add; reversible. Legacy launcher commands are migrated without
//! duplicates. `menu-*` never touches other entries (verified after editing).
//!
//! ```text
//! cosmic-app-organizer shortcut add | remove | status
//! cosmic-app-organizer shortcut menu-add | menu-remove | menu-status
//! ```

use common::ron_bindings::{scan_bindings, Binding};
use std::path::PathBuf;

const NATIVE: &str = "): System(AppLibrary),";

pub const TOOL_KEY: &str = "organizer";

/// Old Rust install directory (`~/.local/share/…`),
/// from before `~/pop-tools`: old shortcuts are still recognized there.
pub const LEGACY_INSTALL_DIR: &str = "cosmic-app-organizer-rs";

pub fn install_dir() -> PathBuf {
    common::layout::apps_dir(TOOL_KEY)
}

pub fn launcher() -> PathBuf {
    install_dir().join("organizer-launch.sh")
}

fn spawn_line() -> String {
    format!("): Spawn(\"{}\"),", launcher().display())
}

fn legacy_spawn_lines() -> Vec<String> {
    let data = common::xdg::data_home();
    let py_dir = data.join("cosmic-app-organizer");
    vec![
        // Legacy launchers.
        format!(
            "): Spawn(\"{}\"),",
            py_dir.join("organizer-launch.sh").display()
        ),
        format!(
            "): Spawn(\"{}\"),",
            common::layout::legacy_install_dir(LEGACY_INSTALL_DIR)
                .join("organizer-launch.sh")
                .display()
        ),
        format!(
            "): Spawn(\"env ORGANIZER_APPLET=1 python3 {}\"),",
            py_dir.join("main.py").display()
        ),
    ]
}

pub fn shortcut_file() -> PathBuf {
    common::xdg::config_home()
        .join("cosmic")
        .join("com.system76.CosmicSettings.Shortcuts")
        .join("v1")
        .join("custom")
}

fn backup_path(path: &std::path::Path) -> PathBuf {
    match path.file_name() {
        Some(name) => {
            let mut n = name.to_os_string();
            n.push(".bak");
            path.with_file_name(n)
        }
        None => path.with_extension("bak"),
    }
}

fn backup(path: &std::path::Path) -> std::io::Result<bool> {
    let bak = backup_path(path);
    if bak.exists() {
        return Ok(false);
    }
    std::fs::copy(path, &bak)?;
    Ok(true)
}

fn super_entry(spawn: &str) -> String {
    format!("    (\n        modifiers: [\n            Super,\n        ],\n    {spawn}\n")
}

/// Applies the `add` transformation to a RON text. Returns
/// `(new text, message)` or `None` if the structure is unexpected.
fn apply_add(text: &str, spawn: &str) -> Option<(String, &'static str)> {
    if let Some(old) = legacy_spawn_lines().into_iter().find(|l| text.contains(l)) {
        return Some((
            text.replace(&old, spawn),
            "✓ Super shortcut migrated to the fast launcher.",
        ));
    }
    if text.contains(NATIVE) {
        return Some((text.replace(NATIVE, spawn), "✓ Super key -> app organizer."));
    }
    // The lone-Super entry is missing (shortcuts reset): create
    // it. It has no `key` field, only a modifier.
    let idx = text.trim_end().rfind('}')?;
    let mut out = String::with_capacity(text.len() + 96);
    out.push_str(&text[..idx]);
    out.push_str(&super_entry(spawn));
    out.push_str(&text[idx..]);
    Some((out, "✓ Super key -> app organizer."))
}

pub fn add() -> i32 {
    let path = shortcut_file();
    if !path.exists() {
        eprintln!("!! Shortcuts file not found:\n   {}", path.display());
        return 1;
    }
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("!! Cannot read: {e}");
            return 1;
        }
    };
    let spawn = spawn_line();
    if text.contains(&spawn) {
        println!("✓ Super already launches the organizer.");
        return 0;
    }
    match backup(&path) {
        Ok(true) => println!("✓ Backup created: {}", backup_path(&path).display()),
        Ok(false) => {}
        Err(e) => {
            eprintln!("!! Cannot back up: {e}");
            return 1;
        }
    }
    let Some((new_text, message)) = apply_add(&text, &spawn) else {
        eprintln!("!! Unexpected structure, file unchanged.");
        return 1;
    };
    if let Err(e) = std::fs::write(&path, new_text) {
        eprintln!("!! Cannot write: {e}");
        return 1;
    }
    println!("{message}");
    println!("→ If it does not apply right away, log out and back in.");
    0
}

pub fn remove() -> i32 {
    let path = shortcut_file();
    if !path.exists() {
        println!("Nothing to do (file missing).");
        return 0;
    }
    let text = match std::fs::read_to_string(&path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("!! Cannot read: {e}");
            return 1;
        }
    };
    let mut candidates = vec![spawn_line()];
    candidates.extend(legacy_spawn_lines());
    for spawn in candidates {
        if text.contains(&spawn) {
            if let Err(e) = std::fs::write(&path, text.replace(&spawn, NATIVE)) {
                eprintln!("!! Cannot write: {e}");
                return 1;
            }
            println!("✓ Restored: Super -> native library (AppLibrary).");
            return 0;
        }
    }
    println!("The shortcut was not active.");
    0
}

pub fn is_active() -> bool {
    std::fs::read_to_string(shortcut_file())
        .map(|t| t.contains(&spawn_line()))
        .unwrap_or(false)
}

pub fn status() -> i32 {
    if is_active() {
        println!("Super -> organizer (active)");
    } else {
        println!("Super -> AppLibrary (native)");
    }
    0
}

pub fn cli(args: &[String]) -> i32 {
    match args.first().map(String::as_str) {
        Some("add") => add(),
        Some("remove") => remove(),
        Some("menu-add") => menu_add(),
        Some("menu-remove") => menu_remove(),
        Some("menu-status") => menu_status(),
        _ => status(),
    }
}

pub fn menu_launcher() -> PathBuf {
    install_dir().join("menu-launch.sh")
}

fn legacy_menu_launcher() -> PathBuf {
    common::layout::legacy_install_dir(LEGACY_INSTALL_DIR).join("menu-launch.sh")
}

fn ron_string(s: &str) -> String {
    format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The `Super+space -> Spawn(launcher)` entry, in COSMIC's format (key in
/// quotes). `indent`: prefix of the first line.
fn menu_entry(launcher: &str, indent: &str) -> String {
    format!(
        "{indent}(\n        modifiers: [\n            Super,\n        ],\n        key: \"space\",\n    ): Spawn({}),",
        ron_string(launcher)
    )
}

#[derive(Debug, PartialEq, Eq)]
enum MenuEdit {
    Added,
    Migrated(String),
    AlreadyActive,
}

#[derive(Debug, PartialEq, Eq)]
enum MenuError {
    Structure,
    Conflict(String),
}

/// Super+space actions replaced without asking: the old Python menu
/// (`cosmic-app-menu`), our own menu at the old location and COSMIC's
/// default action.
fn is_replaceable(b: &Binding) -> bool {
    b.action.trim() == "System(InputSourceSwitch)"
        || b.spawn_arg().is_some_and(|p| {
            p.ends_with("cosmic-app-menu/app-menu-launch.sh")
                || p == legacy_menu_launcher().display().to_string()
        })
}

/// Comparable form of an entry: `(modifiers, key, action)`.
#[derive(PartialEq)]
struct Signature {
    modifiers: Vec<String>,
    key: Option<String>,
    action: String,
}

fn others(text: &str) -> Option<Vec<Signature>> {
    let (list, _) = scan_bindings(text)?;
    Some(
        list.into_iter()
            .filter(|b| !b.is_super_space())
            .map(|b| Signature {
                modifiers: b.modifiers,
                key: b.key,
                action: b.action,
            })
            .collect(),
    )
}

/// `Ok(after)` only if the edit touched no entry other than
/// Super+space (including lone Super).
fn guarded(before: &str, after: String) -> Result<String, MenuError> {
    match (others(before), others(&after)) {
        (Some(a), Some(b)) if a == b => Ok(after),
        _ => Err(MenuError::Structure),
    }
}

fn apply_menu_add(text: &str, launcher: &str) -> Result<(String, MenuEdit), MenuError> {
    let (list, close) = scan_bindings(text).ok_or(MenuError::Structure)?;
    let existing = list.iter().find(|b| b.is_super_space());
    if let Some(b) = existing {
        if b.spawn_arg().as_deref() == Some(launcher) {
            return Ok((text.to_string(), MenuEdit::AlreadyActive));
        }
        if !is_replaceable(b) {
            return Err(MenuError::Conflict(b.action.clone()));
        }
        let mut out = String::with_capacity(text.len() + 64);
        out.push_str(&text[..b.start]);
        out.push_str(menu_entry(launcher, "").trim_end_matches(','));
        out.push(',');
        out.push_str(&text[b.end..]);
        let out = guarded(text, out)?;
        return Ok((out, MenuEdit::Migrated(b.action.clone())));
    }
    // Missing: add it right after the last entry (the final layout
    // of the file is preserved).
    let head = text[..close].trim_end();
    let comma = if head.ends_with(',') || head.ends_with('{') {
        ""
    } else {
        ","
    };
    let mut out = String::with_capacity(text.len() + 160);
    out.push_str(head);
    out.push_str(comma);
    out.push('\n');
    out.push_str(&menu_entry(launcher, "    "));
    out.push_str(&text[head.len()..]);
    Ok((guarded(text, out)?, MenuEdit::Added))
}

/// `Ok(None)` if it is not there.
fn apply_menu_remove(text: &str, launcher: &str) -> Result<Option<String>, MenuError> {
    let (list, _) = scan_bindings(text).ok_or(MenuError::Structure)?;
    let Some(b) = list
        .iter()
        .find(|b| b.is_super_space() && b.spawn_arg().as_deref() == Some(launcher))
    else {
        return Ok(None);
    };
    let bytes = text.as_bytes();
    let mut start = b.start;
    while start > 0 && matches!(bytes[start - 1], b' ' | b'\t') {
        start -= 1;
    }
    let mut end = b.end;
    while end < bytes.len() && matches!(bytes[end], b' ' | b'\t') {
        end += 1;
    }
    if bytes.get(end) == Some(&b'\r') {
        end += 1;
    }
    if bytes.get(end) == Some(&b'\n') && (start == 0 || bytes[start - 1] == b'\n') {
        end += 1;
    } else {
        start = b.start; // the entry shares its line: only it is removed
        end = b.end;
    }
    let out = format!("{}{}", &text[..start], &text[end..]);
    Ok(Some(guarded(text, out)?))
}

/// Destination of the backup before a modification: `custom.bak`, otherwise
/// `custom.menu.bak`, otherwise `custom.menu.<timestamp>.bak` (and `-N` if that name
/// exists too). Never names an existing file: previous
/// backups are never overwritten.
fn menu_backup_target(
    path: &std::path::Path,
    exists: &dyn Fn(&std::path::Path) -> bool,
    stamp: u64,
) -> PathBuf {
    let primary = backup_path(path);
    if !exists(&primary) {
        return primary;
    }
    let base = path
        .file_name()
        .map(|f| f.to_string_lossy().into_owned())
        .unwrap_or_default();
    let secondary = path.with_file_name(format!("{base}.menu.bak"));
    if !exists(&secondary) {
        return secondary;
    }
    let mut candidate = path.with_file_name(format!("{base}.menu.{stamp}.bak"));
    let mut n = 1;
    while exists(&candidate) {
        candidate = path.with_file_name(format!("{base}.menu.{stamp}-{n}.bak"));
        n += 1;
    }
    candidate
}

/// Backs the file up before each modification. The first backup
/// (`.bak` or `.menu.bak`) is kept as is; later ones are
/// timestamped.
fn menu_backup(path: &std::path::Path) -> std::io::Result<PathBuf> {
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let target = menu_backup_target(path, &|p| p.exists(), stamp);
    std::fs::copy(path, &target)?;
    Ok(target)
}

/// Writes `text` to `path` atomically (neighbouring temp file +
/// rename): a crash never leaves a truncated shortcuts file.
///
/// If `path` is a symlink, its **target** is replaced (the
/// link stays a link); the original file mode is kept.
fn write_atomic(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    // Real path: otherwise the rename would overwrite the link itself. A
    // missing file (or broken link) has nothing to resolve: keep `path`.
    let target = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let perms = std::fs::metadata(&target).ok().map(|m| m.permissions());
    let mut name = target
        .file_name()
        .map(|f| f.to_os_string())
        .unwrap_or_default();
    name.push(format!(".{}.tmp", std::process::id()));
    let tmp = target.with_file_name(name);
    let written = std::fs::write(&tmp, text).and_then(|()| match perms {
        Some(p) => std::fs::set_permissions(&tmp, p),
        None => Ok(()),
    });
    if let Err(e) = written {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    std::fs::rename(&tmp, &target).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

fn menu_add_at(path: &std::path::Path, launcher: &str) -> i32 {
    // Without the launcher Super+Space would do nothing: refuse before any write.
    if !std::path::Path::new(launcher).is_file() {
        eprintln!(
            "!! Launcher missing: {launcher}\n   \
             Install it first with dist/install.sh --menu; file unchanged."
        );
        return 1;
    }
    if !path.exists() {
        eprintln!("!! Shortcuts file not found:\n   {}", path.display());
        return 1;
    }
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("!! Cannot read: {e}");
            return 1;
        }
    };
    let (new_text, edit) = match apply_menu_add(&text, launcher) {
        Ok(r) => r,
        Err(MenuError::Structure) => {
            eprintln!("!! Unexpected structure, file unchanged.");
            return 1;
        }
        Err(MenuError::Conflict(action)) => {
            eprintln!(
                "!! Super+Space is already bound to: {action}\n   \
                 File unchanged (remove that shortcut first)."
            );
            return 1;
        }
    };
    if edit == MenuEdit::AlreadyActive {
        println!("✓ Super+Space already launches the menu.");
        return 0;
    }
    match menu_backup(path) {
        Ok(bak) => println!("✓ Backup created: {}", bak.display()),
        Err(e) => {
            eprintln!("!! Cannot back up: {e}");
            return 1;
        }
    }
    if let Err(e) = write_atomic(path, &new_text) {
        eprintln!("!! Cannot write: {e}");
        return 1;
    }
    match edit {
        MenuEdit::Migrated(old) => {
            println!("✓ Super+Space migrated (old action: {old}) -> system menu.")
        }
        _ => println!("✓ Super+Space -> system menu."),
    }
    println!("→ If it does not apply right away, log out and back in.");
    0
}

fn menu_remove_at(path: &std::path::Path, launcher: &str) -> i32 {
    if !path.exists() {
        println!("Nothing to do (file missing).");
        return 0;
    }
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) => {
            eprintln!("!! Cannot read: {e}");
            return 1;
        }
    };
    match apply_menu_remove(&text, launcher) {
        Ok(Some(new_text)) => {
            if let Err(e) = write_atomic(path, &new_text) {
                eprintln!("!! Cannot write: {e}");
                return 1;
            }
            println!("✓ Super+Space removed (COSMIC returns to its default behavior).");
            0
        }
        Ok(None) => {
            println!("The Super+Space menu shortcut was not active.");
            0
        }
        Err(_) => {
            eprintln!("!! Unexpected structure, file unchanged.");
            1
        }
    }
}

pub fn menu_add() -> i32 {
    menu_add_at(&shortcut_file(), &menu_launcher().display().to_string())
}

pub fn menu_remove() -> i32 {
    let file = shortcut_file();
    let old = legacy_menu_launcher().display().to_string();
    if std::fs::read_to_string(&file)
        .is_ok_and(|t| matches!(apply_menu_remove(&t, &old), Ok(Some(_))))
    {
        return menu_remove_at(&file, &old);
    }
    menu_remove_at(&file, &menu_launcher().display().to_string())
}

fn menu_status_text(text: &str, launcher: &str) -> String {
    match scan_bindings(text).and_then(|(l, _)| l.into_iter().find(Binding::is_super_space)) {
        Some(b) if b.spawn_arg().as_deref() == Some(launcher) => {
            "Super+Space -> system menu (active)".to_string()
        }
        Some(b) => format!("Super+Space -> {} (other action)", b.action),
        None => "Super+Space -> (COSMIC default)".to_string(),
    }
}

pub fn menu_status() -> i32 {
    let text = std::fs::read_to_string(shortcut_file()).unwrap_or_default();
    println!(
        "{}",
        menu_status_text(&text, &menu_launcher().display().to_string())
    );
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_the_native_binding() {
        let src = "(\n    (\n        modifiers: [ Super ],\n    ): System(AppLibrary),\n)\n";
        let (out, _) = apply_add(src, "): Spawn(\"/x\"),").unwrap();
        assert!(out.contains("): Spawn(\"/x\"),"));
        assert!(!out.contains("System(AppLibrary)"));
    }

    #[test]
    fn creates_the_entry_when_super_is_missing() {
        let src = "{\n    (): System(Other),\n}\n";
        let (out, _) = apply_add(src, "): Spawn(\"/x\"),").unwrap();
        assert!(out.contains("modifiers: ["));
        assert!(out.contains("): Spawn(\"/x\"),"));
        assert!(out.trim_end().ends_with('}'));
    }

    #[test]
    fn refuses_a_file_without_closing_brace() {
        assert!(apply_add("no RON here\n", "): Spawn(\"/x\"),").is_none());
    }

    #[test]
    fn backup_target_never_names_an_existing_file() {
        let p = std::path::Path::new("/d/custom");
        let none = |_: &std::path::Path| false;
        assert_eq!(
            menu_backup_target(p, &none, 7),
            std::path::Path::new("/d/custom.bak")
        );
        let bak = |q: &std::path::Path| q.ends_with("custom.bak");
        assert_eq!(
            menu_backup_target(p, &bak, 7),
            std::path::Path::new("/d/custom.menu.bak")
        );
        let both =
            |q: &std::path::Path| q.ends_with("custom.bak") || q.ends_with("custom.menu.bak");
        assert_eq!(
            menu_backup_target(p, &both, 7),
            std::path::Path::new("/d/custom.menu.7.bak")
        );
        let same_second = |q: &std::path::Path| !q.ends_with("custom.menu.7-1.bak");
        assert_eq!(
            menu_backup_target(p, &same_second, 7),
            std::path::Path::new("/d/custom.menu.7-1.bak")
        );
    }

    #[test]
    fn backup_name_keeps_the_original_file_name() {
        let p = std::path::Path::new("/tmp/plugins_wings");
        assert_eq!(
            backup_path(p),
            std::path::Path::new("/tmp/plugins_wings.bak")
        );
    }

    const LAUNCHER: &str = "/h/.local/share/cosmic-app-organizer-rs/menu-launch.sh";

    const SAMPLE: &str = r#"{
    (
        modifiers: [
            Super,
            Shift,
        ],
        key: "Down",
    ): Focus(Down),
    (
        modifiers: [],
        key: "Print",
    ): System(Screenshot),
    (
        modifiers: [
            Super,
        ],
    ): Spawn("/h/.local/share/cosmic-app-organizer-rs/organizer-launch.sh"),
    (
        modifiers: [
            Super,
        ],
        key: "l",
    ): System(Launcher),
}"#;

    fn legacy_menu() -> String {
        SAMPLE.replace(
            "    (\n        modifiers: [\n            Super,\n        ],\n        key: \"l\",",
            "    (\n        modifiers: [\n            Super,\n        ],\n        key: space,\n    ): Spawn(\"/h/.local/share/cosmic-app-menu/app-menu-launch.sh\"),\n    (\n        modifiers: [\n            Super,\n        ],\n        key: \"l\",",
        )
    }

    fn bindings(text: &str) -> Vec<Binding> {
        scan_bindings(text).expect("RON valide").0
    }

    #[test]
    fn scanner_reads_modifiers_keys_and_actions() {
        let b = bindings(SAMPLE);
        assert_eq!(b.len(), 4);
        assert_eq!(b[0].modifiers, ["Super", "Shift"]);
        assert_eq!(b[0].key.as_deref(), Some("Down"));
        assert_eq!(b[0].action, "Focus(Down)");
        assert_eq!(b[1].modifiers, Vec::<String>::new());
        assert_eq!(b[2].key, None);
        assert!(b[2].spawn_arg().unwrap().ends_with("organizer-launch.sh"));
        assert!(!b[2].is_super_space());
    }

    #[test]
    fn scanner_accepts_bare_and_quoted_space_keys() {
        let b = bindings(&legacy_menu());
        let sp: Vec<_> = b.iter().filter(|b| b.is_super_space()).collect();
        assert_eq!(sp.len(), 1);
        assert_eq!(sp[0].key.as_deref(), Some("space"));
        let quoted = SAMPLE.replace("key: \"l\"", "key: \"space\"");
        assert!(bindings(&quoted).iter().any(Binding::is_super_space));
    }

    #[test]
    fn scanner_ignores_comments_and_parens_inside_strings() {
        let text = "{\n    // (Super): trap\n    (\n        modifiers: [Super],\n        key: \"x\",\n    ): Spawn(\"echo ), }\"), /* ( */\n}";
        let b = bindings(text);
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].spawn_arg().unwrap(), "echo ), }");
    }

    #[test]
    fn scanner_rejects_foreign_structures() {
        assert!(scan_bindings("not RON").is_none());
        assert!(scan_bindings("").is_none());
        assert!(scan_bindings("{ (modifiers: [Super]) Spawn(\"x\") }").is_none());
        assert!(scan_bindings("{ (modifiers: [Super]): Spawn(\"x\"),").is_none());
    }

    #[test]
    fn ron_strings_round_trip() {
        for s in ["/plain/path.sh", "/a b/\"quoted\"", "back\\slash"] {
            let b = Binding {
                start: 0,
                end: 0,
                modifiers: vec![],
                key: None,
                action: format!("Spawn({})", ron_string(s)),
            };
            assert_eq!(b.spawn_arg().as_deref(), Some(s));
        }
    }

    #[test]
    fn menu_add_appends_and_leaves_every_other_entry_alone() {
        let (out, edit) = apply_menu_add(SAMPLE, LAUNCHER).unwrap();
        assert_eq!(edit, MenuEdit::Added);
        let before = bindings(SAMPLE);
        let after = bindings(&out);
        assert_eq!(after.len(), before.len() + 1);
        for (a, b) in before.iter().zip(&after) {
            assert_eq!(
                (&a.modifiers, &a.key, &a.action),
                (&b.modifiers, &b.key, &b.action)
            );
        }
        let new = after.last().unwrap();
        assert!(new.is_super_space());
        assert_eq!(new.key.as_deref(), Some("space"));
        assert_eq!(new.spawn_arg().as_deref(), Some(LAUNCHER));
        assert!(out.contains("key: \"space\""), "key in quotes like COSMIC");
        assert!(out.contains("modifiers: [\n            Super,\n        ],\n    ): Spawn(\"/h/.local/share/cosmic-app-organizer-rs/organizer-launch.sh\"),"));
    }

    #[test]
    fn super_migrates_from_the_old_rust_location_without_duplicate() {
        let old =
            common::layout::legacy_install_dir(LEGACY_INSTALL_DIR).join("organizer-launch.sh");
        let text = format!(
            "{{\n    (\n        modifiers: [\n            Super,\n        ],\n    ): Spawn(\"{}\"),\n}}\n",
            old.display()
        );
        let (out, _) = apply_add(&text, &spawn_line()).unwrap();
        assert!(out.contains(&spawn_line()));
        assert!(!out.contains(LEGACY_INSTALL_DIR));
        assert_eq!(out.matches("Super,").count(), 1);
        assert!(out.contains(&spawn_line()));
    }

    #[test]
    fn menu_migrates_from_the_old_rust_location() {
        let old = legacy_menu_launcher().display().to_string();
        let text = format!("{{\n{}\n}}\n", menu_entry(&old, "    "));
        let (out, edit) = apply_menu_add(&text, LAUNCHER).unwrap();
        assert!(matches!(edit, MenuEdit::Migrated(_)));
        assert!(out.contains(LAUNCHER) && !out.contains(&old));
        assert_eq!(out.matches("space").count(), 1);
        // The uninstaller still recognizes the old entry.
        assert!(apply_menu_remove(&text, &old).unwrap().is_some());
    }

    #[test]
    fn menu_add_is_idempotent() {
        let (once, _) = apply_menu_add(SAMPLE, LAUNCHER).unwrap();
        let (twice, edit) = apply_menu_add(&once, LAUNCHER).unwrap();
        assert_eq!(edit, MenuEdit::AlreadyActive);
        assert_eq!(once, twice);
    }

    #[test]
    fn menu_add_fixes_a_missing_trailing_comma() {
        let text = SAMPLE.replace("System(Launcher),\n}", "System(Launcher)\n}");
        let (out, _) = apply_menu_add(&text, LAUNCHER).unwrap();
        assert_eq!(bindings(&out).len(), 5, "still a valid table");
    }

    #[test]
    fn menu_add_works_on_an_empty_table() {
        let (out, _) = apply_menu_add("{\n}", LAUNCHER).unwrap();
        assert_eq!(bindings(&out).len(), 1);
        let (out, _) = apply_menu_add("{}", LAUNCHER).unwrap();
        assert_eq!(bindings(&out).len(), 1);
    }

    #[test]
    fn menu_add_migrates_the_old_python_menu() {
        let legacy = legacy_menu();
        let (out, edit) = apply_menu_add(&legacy, LAUNCHER).unwrap();
        assert!(matches!(edit, MenuEdit::Migrated(a) if a.contains("app-menu-launch.sh")));
        let after = bindings(&out);
        assert_eq!(
            after.len(),
            bindings(&legacy).len(),
            "replaced, not duplicated"
        );
        assert_eq!(after.iter().filter(|b| b.is_super_space()).count(), 1);
        assert!(!out.contains("cosmic-app-menu"));
        assert!(out.contains("key: \"space\""));
    }

    #[test]
    fn menu_add_replaces_the_default_input_source_binding() {
        let text = SAMPLE.replace(
            "key: \"l\",\n    ): System(Launcher)",
            "key: \"space\",\n    ): System(InputSourceSwitch)",
        );
        let (out, edit) = apply_menu_add(&text, LAUNCHER).unwrap();
        assert!(matches!(edit, MenuEdit::Migrated(_)));
        assert!(!out.contains("InputSourceSwitch"));
    }

    #[test]
    fn menu_add_refuses_to_override_someone_elses_binding() {
        let text = SAMPLE.replace(
            "key: \"l\",\n    ): System(Launcher)",
            "key: \"space\",\n    ): Spawn(\"rofi\")",
        );
        assert_eq!(
            apply_menu_add(&text, LAUNCHER),
            Err(MenuError::Conflict("Spawn(\"rofi\")".into()))
        );
    }

    #[test]
    fn menu_add_refuses_a_malformed_file() {
        assert_eq!(
            apply_menu_add("not RON", LAUNCHER),
            Err(MenuError::Structure)
        );
    }

    #[test]
    fn menu_remove_undoes_menu_add_exactly() {
        for src in [
            SAMPLE.to_string(),
            format!("{}\n", SAMPLE.replace("}", "\n}")),
        ] {
            let (added, _) = apply_menu_add(&src, LAUNCHER).unwrap();
            let removed = apply_menu_remove(&added, LAUNCHER).unwrap().unwrap();
            assert_eq!(removed, src, "aller-retour identique");
        }
    }

    #[test]
    fn menu_remove_only_touches_our_entry() {
        assert_eq!(apply_menu_remove(SAMPLE, LAUNCHER), Ok(None));
        // The old Python menu is not ours: do not remove it.
        assert_eq!(apply_menu_remove(&legacy_menu(), LAUNCHER), Ok(None));
        let (added, _) = apply_menu_add(SAMPLE, LAUNCHER).unwrap();
        let removed = apply_menu_remove(&added, LAUNCHER).unwrap().unwrap();
        assert!(bindings(&removed).iter().any(|b| b.key.is_none()
            && b.spawn_arg()
                .is_some_and(|p| p.ends_with("organizer-launch.sh"))));
    }

    #[test]
    fn menu_status_reports_the_three_states() {
        assert_eq!(
            menu_status_text(SAMPLE, LAUNCHER),
            "Super+Space -> (COSMIC default)"
        );
        let (added, _) = apply_menu_add(SAMPLE, LAUNCHER).unwrap();
        assert_eq!(
            menu_status_text(&added, LAUNCHER),
            "Super+Space -> system menu (active)"
        );
        assert!(menu_status_text(&legacy_menu(), LAUNCHER).contains("other action"));
    }

    #[test]
    fn write_atomic_follows_symlinks_and_keeps_the_mode() {
        use std::os::unix::fs::{symlink, PermissionsExt};
        let dir = std::env::temp_dir().join(format!("menu-atomic-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let real_dir = dir.join("real");
        std::fs::create_dir_all(&real_dir).unwrap();
        let real = real_dir.join("custom");
        std::fs::write(&real, "avant").unwrap();
        std::fs::set_permissions(&real, std::fs::Permissions::from_mode(0o640)).unwrap();
        let link = dir.join("link");
        symlink(&real, &link).unwrap();

        write_atomic(&link, "after").unwrap();

        assert!(
            std::fs::symlink_metadata(&link)
                .unwrap()
                .file_type()
                .is_symlink(),
            "the link must stay a link"
        );
        assert_eq!(std::fs::read_to_string(&real).unwrap(), "after");
        let mode = std::fs::metadata(&real).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o640);
        // Ordinary file and new file: always written.
        write_atomic(&real, "again").unwrap();
        assert_eq!(std::fs::read_to_string(&link).unwrap(), "again");
        let fresh = dir.join("neuf");
        write_atomic(&fresh, "x").unwrap();
        assert_eq!(std::fs::read_to_string(&fresh).unwrap(), "x");
        let leftovers = std::fs::read_dir(&real_dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .count();
        assert_eq!(leftovers, 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn menu_add_and_remove_on_disk_with_backups() {
        let dir = std::env::temp_dir().join(format!("menu-shortcut-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("custom");
        std::fs::write(&file, SAMPLE).unwrap();

        // Launcher missing: flat refusal, nothing written or backed up.
        let missing = dir.join("menu-launch.sh");
        let launcher_path = missing.display().to_string();
        assert_eq!(menu_add_at(&file, &launcher_path), 1);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), SAMPLE);
        assert!(!dir.join("custom.bak").exists());
        std::fs::write(&missing, "#!/bin/sh\n").unwrap();
        let launcher = launcher_path.as_str();

        assert_eq!(menu_add_at(&file, launcher), 0);
        assert_eq!(
            std::fs::read_to_string(dir.join("custom.bak")).unwrap(),
            SAMPLE
        );
        assert!(bindings(&std::fs::read_to_string(&file).unwrap())
            .iter()
            .any(Binding::is_super_space));
        // Idempotent: no second backup, no modification.
        let after_first = std::fs::read_to_string(&file).unwrap();
        assert_eq!(menu_add_at(&file, launcher), 0);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), after_first);

        assert_eq!(menu_remove_at(&file, launcher), 0);
        assert_eq!(std::fs::read_to_string(&file).unwrap(), SAMPLE);
        let leftovers: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .filter(|e| e.file_name().to_string_lossy().ends_with(".tmp"))
            .collect();
        assert!(leftovers.is_empty());

        // An older `.bak` is never overwritten: the backup goes to `.menu.bak`.
        std::fs::write(dir.join("custom.bak"), "old").unwrap();
        assert_eq!(menu_add_at(&file, launcher), 0);
        assert_eq!(
            std::fs::read_to_string(dir.join("custom.bak")).unwrap(),
            "old"
        );
        assert_eq!(
            std::fs::read_to_string(dir.join("custom.menu.bak")).unwrap(),
            SAMPLE
        );

        // Third modification: `.bak` and `.menu.bak` are kept, a
        // timestamped backup is added (no more modifications without a net).
        assert_eq!(menu_remove_at(&file, launcher), 0);
        assert_eq!(menu_add_at(&file, launcher), 0);
        assert_eq!(
            std::fs::read_to_string(dir.join("custom.bak")).unwrap(),
            "old"
        );
        let stamped: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("custom.menu.") && n != "custom.menu.bak")
            .collect();
        assert_eq!(stamped.len(), 1, "{stamped:?}");
        assert_eq!(
            std::fs::read_to_string(dir.join(&stamped[0])).unwrap(),
            SAMPLE
        );

        // Missing / unreadable file: error code, nothing is created.
        assert_eq!(menu_add_at(&dir.join("missing"), launcher), 1);
        assert!(!dir.join("missing").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
