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

/// Empties `~/.local/share/Trash/{files,info}` (existing subfolders only).
pub fn empty_trash() -> std::io::Result<()> {
    let base = common::xdg::home().join(".local/share/Trash");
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
}
