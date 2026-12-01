//! Local cleanup operations. `empty_dir` removes the folder's **contents** (not the folder itself);
//! per-entry errors are ignored, but a missing/unreadable folder is reported.

use std::path::Path;

/// Empties `path`. `read_dir` fails if `path` does not exist; individual removal failures are ignored.
pub fn empty_dir(path: &Path) -> std::io::Result<()> {
    for entry in std::fs::read_dir(path)? {
        let Ok(entry) = entry else { continue };
        let p = entry.path();
        let _ = if p.is_dir() {
            std::fs::remove_dir_all(&p)
        } else {
            std::fs::remove_file(&p)
        };
    }
    Ok(())
}

/// `$XDG_DATA_HOME/Trash` (default `~/.local/share/Trash`).
pub fn trash_dir() -> std::path::PathBuf {
    common::xdg::data_home().join("Trash")
}

/// Empties `{files,info}` under the trash (existing subfolders only).
pub fn empty_trash() -> std::io::Result<()> {
    empty_trash_at(&trash_dir())
}

fn empty_trash_at(base: &Path) -> std::io::Result<()> {
    for sub in ["files", "info"] {
        let d = base.join(sub);
        if d.is_dir() {
            empty_dir(&d)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_dir_removes_contents_keeps_dir() {
        let dir = std::env::temp_dir().join(format!("cm-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub/deep")).unwrap();
        std::fs::write(dir.join("a.txt"), b"x").unwrap();
        std::fs::write(dir.join("sub/b.txt"), b"y").unwrap();

        empty_dir(&dir).unwrap();

        assert!(dir.is_dir(), "the folder itself stays");
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn empty_dir_missing_path_is_err() {
        assert!(empty_dir(Path::new("/nope/definitely/not/here")).is_err());
    }

    #[test]
    fn empty_trash_at_empties_files_and_info() {
        let base = std::env::temp_dir().join(format!("cm-trash-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(base.join("files")).unwrap();
        std::fs::create_dir_all(base.join("info")).unwrap();
        std::fs::write(base.join("files/a"), b"x").unwrap();
        std::fs::write(base.join("info/a.trashinfo"), b"y").unwrap();

        empty_trash_at(&base).unwrap();

        assert_eq!(std::fs::read_dir(base.join("files")).unwrap().count(), 0);
        assert_eq!(std::fs::read_dir(base.join("info")).unwrap().count(), 0);
        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn trash_dir_follows_data_home() {
        assert_eq!(trash_dir(), common::xdg::data_home().join("Trash"));
    }
}
