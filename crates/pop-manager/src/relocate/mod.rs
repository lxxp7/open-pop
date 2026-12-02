//! `cosmic-pop-manager relocate`: tidies an installation made **before**
//! `~/pop-tools` (directories `~/.local/share/<name>-rs`, clone and backups under
//! `~/.local/share/pop-manager`) into the single layout:
//!
//! ```text
//! ~/.local/share/<name>-rs                 ->  ~/pop-tools/apps/<key>
//! ~/.local/share/pop-manager/repo          ->  ~/pop-tools/repo
//! ~/.local/share/pop-manager/backups/*     ->  ~/pop-tools/backups/
//! ```
//!
//! Procedure (all or nothing):
//!
//! 1. **Backup first** of what will be rewritten (`.desktop`, units, RON shortcuts
//!    file, panel config, launchers) into
//!    `~/pop-tools/backups/<timestamp>/`.
//! 2. **Move**: `rename` (same volume) or copy verified by SHA-256
//!    (other volume; the old directory is only removed at the end). A **compatibility
//!    symlink** stays at the old location: a process
//!    or launcher still using it keeps working.
//! 3. **Rewrite** of the paths in `.desktop` files, systemd units, launchers,
//!    COSMIC shortcuts and `~/.local/bin` links, then `daemon-reload`. No
//!    service is restarted, no process interrupted.
//! 4. **Verification** (binaries present and `--version`, paths re-read in the
//!    rewritten files, links). On the slightest failure, **full rollback**.
//!
//! Replayable: once tidied, nothing is left to do. `relocate --finish`
//! then removes the compatibility links, if nothing uses them anymore.

use crate::backup;
use crate::cli::{Ctx, Loaded, Opts};
use crate::manifest::Manifest;
use crate::paths::Paths;
use crate::repo::is_repo;
use crate::sha256;
use serde::Serialize;
use std::fs;
use std::io::{self, IsTerminal, Write};
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::time::Duration;

mod apply;
mod cli;
mod finish;
mod plan;
mod text;
mod tree;
mod verify;

use self::{plan::*, text::*, tree::*};
pub use cli::{offer_before, run};
pub use plan::detect;

pub(super) const VERSION_TIMEOUT: Duration = Duration::from_secs(15);
pub(super) const MAX_SCRIPT: u64 = 64 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct DirMove {
    pub label: String,
    pub from: PathBuf,
    pub to: PathBuf,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tool: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize)]
pub struct Found {
    pub moves: Vec<DirMove>,
    pub backups: Option<DirMove>,
    pub conflicts: Vec<String>,
    pub compat_links: Vec<PathBuf>,
}

pub(super) enum Undo {
    Renamed { from: PathBuf, to: PathBuf },
    Copied { to: PathBuf },
    Wrote { path: PathBuf, original: Vec<u8> },
    Retargeted { link: PathBuf, original: PathBuf },
    Entry { from: PathBuf, to: PathBuf },
    BackupsLink { path: PathBuf },
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct Report {
    pub dry_run: bool,
    pub ok: bool,
    pub nothing_to_do: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backup: Option<String>,
    pub steps: Vec<String>,
    pub warnings: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
    pub rolled_back: bool,
}

pub struct Relocator<'a> {
    pub paths: &'a Paths,
    pub init: &'a dyn crate::init::Init,
    pub manifest: &'a Manifest,
    pub force_copy: bool,
}

#[derive(Default)]
pub(super) struct Tx {
    undo: Vec<Undo>,
    swaps: Vec<DirMove>,
    leftovers: Vec<PathBuf>,
    rewritten: Vec<(PathBuf, Vec<(String, String)>)>,
    links: Vec<PathBuf>,
    units_changed: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn whole_paths_only() {
        let old = "/h/.local/share/cosmic-sync-rs";
        assert_eq!(
            replace_path(
                "Exec=/h/.local/share/cosmic-sync-rs/cosmic-sync",
                old,
                "/n/sync"
            ),
            "Exec=/n/sync/cosmic-sync"
        );
        for t in [
            "/h/.local/share/cosmic-sync-rs2/x",
            "/h/.local/share/cosmic-sync-rs-old",
            "ah/h/.local/share/cosmic-sync-rs",
        ] {
            assert!(!mentions(t, old), "{t}");
        }
        assert!(mentions("\"/h/.local/share/cosmic-sync-rs\"", old));
        assert!(mentions(old, old));
        assert_eq!(replace_path("a a", "a", "b"), "b b");
    }

    #[test]
    fn copy_then_compare_detects_a_difference() {
        let tmp = tempfile::tempdir().unwrap();
        let (a, b) = (tmp.path().join("a"), tmp.path().join("b"));
        fs::create_dir_all(a.join("sub")).unwrap();
        fs::write(a.join("f"), "x").unwrap();
        fs::write(a.join("sub/g"), "y").unwrap();
        symlink("f", a.join("l")).unwrap();
        copy_tree(&a, &b).unwrap();
        same_tree(&a, &b).unwrap();
        fs::write(b.join("sub/g"), "z").unwrap();
        assert!(same_tree(&a, &b).is_err());
    }
}
