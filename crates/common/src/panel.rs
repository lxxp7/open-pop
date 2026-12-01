//! Add/remove an applet button in the COSMIC top bar.
//!
//! Tolerant **textual** edit of the RON `~/.config/cosmic/com.system76.CosmicPanel.Panel/v1/plugins_wings`
//! (the whole RON is never rewritten): a line carrying the applet id is inserted in the **2nd list**
//! (right wing), right after the first `], [`. `plugins_wings.bak` is written on first add; `remove`
//! drops every line carrying the id. Writes are atomic (sibling file then `rename`).

use std::io;
use std::path::{Path, PathBuf};

pub fn wing_file() -> PathBuf {
    crate::xdg::config_home()
        .join("cosmic")
        .join("com.system76.CosmicPanel.Panel")
        .join("v1")
        .join("plugins_wings")
}

/// `<file>.bak` (`with_extension` would break a name without an extension).
pub fn backup_path(path: &Path) -> PathBuf {
    match path.file_name() {
        Some(name) => {
            let mut n = name.to_os_string();
            n.push(".bak");
            path.with_file_name(n)
        }
        None => path.with_extension("bak"),
    }
}

/// Inserts `applet_id` right after the first `], [` (start of the 2nd list).
/// `None` if the marker is missing (unexpected structure).
pub fn insert(text: &str, applet_id: &str) -> Option<String> {
    let at = text.find("], [")? + "], [".len();
    let mut out = String::with_capacity(text.len() + applet_id.len() + 8);
    out.push_str(&text[..at]);
    out.push_str(&format!("\n    \"{applet_id}\","));
    out.push_str(&text[at..]);
    Some(out)
}

pub fn without(text: &str, applet_id: &str) -> String {
    text.split_inclusive('\n')
        .filter(|l| !l.contains(applet_id))
        .collect()
}

#[derive(Debug, PartialEq, Eq)]
pub enum Added {
    Done { backup: Option<PathBuf> },
    AlreadyThere,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Removed {
    Done,
    NotThere,
    NoConfig,
}

#[derive(Debug)]
pub enum PanelError {
    /// The panel configuration file does not exist.
    Missing(PathBuf),
    /// No `], [`: the structure is not one we know how to edit.
    Unexpected,
    Io(Step, io::Error),
}

/// The file operation that failed, for the error message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    Read,
    Backup,
    Write,
}

impl Step {
    fn verb(self) -> &'static str {
        match self {
            Step::Read => "read",
            Step::Backup => "back up",
            Step::Write => "write",
        }
    }
}

impl std::fmt::Display for PanelError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PanelError::Missing(p) => write!(f, "config not found: {}", p.display()),
            PanelError::Unexpected => write!(f, "unexpected structure, file not modified"),
            PanelError::Io(step, e) => write!(f, "could not {}: {e}", step.verb()),
        }
    }
}

impl std::error::Error for PanelError {}

/// Writes `text` next to `path` then renames it over, keeping the permissions
/// (also used by `pop-manager` to restore a configuration file).
pub fn write_atomic(path: &Path, text: &str) -> io::Result<()> {
    let tmp = backup_path(path).with_extension("tmp");
    std::fs::write(&tmp, text)?;
    if let Ok(meta) = std::fs::metadata(path) {
        let _ = std::fs::set_permissions(&tmp, meta.permissions());
    }
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

pub fn add(file: &Path, applet_id: &str) -> Result<Added, PanelError> {
    if !file.exists() {
        return Err(PanelError::Missing(file.to_path_buf()));
    }
    let io_err = |step: Step| move |e| PanelError::Io(step, e);
    let text = std::fs::read_to_string(file).map_err(io_err(Step::Read))?;
    if text.contains(applet_id) {
        return Ok(Added::AlreadyThere);
    }
    let bak = backup_path(file);
    let backup = if bak.exists() {
        None
    } else {
        std::fs::copy(file, &bak).map_err(io_err(Step::Backup))?;
        Some(bak)
    };
    let new_text = insert(&text, applet_id).ok_or(PanelError::Unexpected)?;
    write_atomic(file, &new_text).map_err(io_err(Step::Write))?;
    Ok(Added::Done { backup })
}

pub fn remove(file: &Path, applet_id: &str) -> Result<Removed, PanelError> {
    if !file.exists() {
        return Ok(Removed::NoConfig);
    }
    let text = std::fs::read_to_string(file).map_err(|e| PanelError::Io(Step::Read, e))?;
    let kept = without(&text, applet_id);
    if kept.len() == text.len() {
        return Ok(Removed::NotThere);
    }
    write_atomic(file, &kept).map_err(|e| PanelError::Io(Step::Write, e))?;
    Ok(Removed::Done)
}

pub fn is_present(file: &Path, applet_id: &str) -> bool {
    std::fs::read_to_string(file).is_ok_and(|t| t.contains(applet_id))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ID: &str = "com.example.PanelButton";
    const RON: &str = "(wings: Some(([\n  \"a\",\n], [\n  \"b\",\n])))\n";

    fn file(content: &str) -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let f = dir.path().join("plugins_wings");
        std::fs::write(&f, content).unwrap();
        (dir, f)
    }

    #[test]
    fn inserts_after_the_second_list_opening_only() {
        let out = insert(RON, ID).unwrap();
        assert!(out.contains(&format!("], [\n    \"{ID}\",")));
        assert!(
            out.starts_with("(wings: Some(([\n  \"a\",\n"),
            "1re liste intacte"
        );
        assert!(out.ends_with("  \"b\",\n])))\n"));
        assert!(insert("no second list\n", ID).is_none());
    }

    #[test]
    fn add_backs_up_once_and_is_idempotent() {
        let (_d, f) = file(RON);
        let r = add(&f, ID).unwrap();
        assert_eq!(
            r,
            Added::Done {
                backup: Some(backup_path(&f))
            }
        );
        assert_eq!(std::fs::read_to_string(backup_path(&f)).unwrap(), RON);
        assert!(is_present(&f, ID));
        assert_eq!(add(&f, ID).unwrap(), Added::AlreadyThere);
        // A second button does not overwrite the original backup.
        let r = add(&f, "other.PanelButton").unwrap();
        assert_eq!(r, Added::Done { backup: None });
        assert_eq!(std::fs::read_to_string(backup_path(&f)).unwrap(), RON);
    }

    #[test]
    fn remove_is_the_exact_inverse_of_add() {
        let (_d, f) = file(RON);
        add(&f, ID).unwrap();
        assert_eq!(remove(&f, ID).unwrap(), Removed::Done);
        assert_eq!(std::fs::read_to_string(&f).unwrap(), RON);
        assert_eq!(remove(&f, ID).unwrap(), Removed::NotThere);
        assert!(!is_present(&f, ID));
    }

    #[test]
    fn missing_or_unexpected_files_are_reported_and_left_alone() {
        let dir = tempfile::tempdir().unwrap();
        let absent = dir.path().join("absent");
        assert!(matches!(add(&absent, ID), Err(PanelError::Missing(_))));
        assert_eq!(remove(&absent, ID).unwrap(), Removed::NoConfig);
        assert!(!is_present(&absent, ID));
        let (_d, f) = file("nothing usable\n");
        assert!(matches!(add(&f, ID), Err(PanelError::Unexpected)));
        assert_eq!(std::fs::read_to_string(&f).unwrap(), "nothing usable\n");
    }

    #[test]
    fn atomic_write_leaves_no_temporary_file_and_keeps_permissions() {
        use std::os::unix::fs::PermissionsExt;
        let (d, f) = file(RON);
        std::fs::set_permissions(&f, std::fs::Permissions::from_mode(0o640)).unwrap();
        add(&f, ID).unwrap();
        let mode = std::fs::metadata(&f).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o640);
        let names: Vec<String> = std::fs::read_dir(d.path())
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert!(names.iter().all(|n| !n.ends_with(".tmp")), "{names:?}");
    }

    #[test]
    fn backup_name_keeps_the_original() {
        assert_eq!(
            backup_path(Path::new("/x/plugins_wings")),
            Path::new("/x/plugins_wings.bak")
        );
    }
}
