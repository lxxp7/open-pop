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

const VERSION_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_SCRIPT: u64 = 64 * 1024;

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

impl Found {
    pub fn pending(&self) -> bool {
        !self.moves.is_empty() || self.backups.is_some()
    }

    pub fn all_moves(&self) -> impl Iterator<Item = &DirMove> {
        self.moves.iter().chain(self.backups.iter())
    }

    pub fn describe(&self) -> Vec<String> {
        self.all_moves()
            .map(|m| format!("{}: {} -> {}", m.label, m.from.display(), m.to.display()))
            .collect()
    }
}

fn classify(label: &str, tool: Option<&str>, from: PathBuf, to: PathBuf, f: &mut Found) {
    let Ok(meta) = fs::symlink_metadata(&from) else {
        return;
    };
    if meta.file_type().is_symlink() {
        // Compatibility link (or user link: nothing is touched).
        if let (Ok(a), Ok(b)) = (fs::canonicalize(&from), fs::canonicalize(&to)) {
            if a == b {
                f.compat_links.push(from);
            }
        }
        return;
    }
    if !meta.is_dir() {
        return;
    }
    if to == from || to.starts_with(&from) {
        f.conflicts.push(format!(
            "{label}: {} is in {}",
            to.display(),
            from.display()
        ));
        return;
    }
    let to_state = match fs::read_dir(&to) {
        Ok(mut it) => Some(it.next().is_none()),
        Err(_) if fs::symlink_metadata(&to).is_ok() => None,
        Err(_) => Some(true),
    };
    match to_state {
        Some(true) => f.moves.push(dm(label, tool, from, to)),
        Some(false) => f.conflicts.push(format!(
            "{label}: {} already exists and is not empty (the old {} is left as is)",
            to.display(),
            from.display()
        )),
        None => f.conflicts.push(format!(
            "{label}: {} already exists and is not a directory",
            to.display()
        )),
    }
}

fn dm(label: &str, tool: Option<&str>, from: PathBuf, to: PathBuf) -> DirMove {
    DirMove {
        label: label.to_string(),
        from,
        to,
        tool: tool.map(String::from),
    }
}

pub fn detect(paths: &Paths, manifest: &Manifest) -> Found {
    let mut f = Found::default();
    for tool in &manifest.tools {
        if let Some(from) = paths.legacy_v2_dir(tool) {
            classify(
                &tool.key,
                Some(&tool.key),
                from,
                paths.app_dir(&tool.key),
                &mut f,
            );
        }
    }
    let old_repo = paths.legacy_repo();
    let is_link = fs::symlink_metadata(&old_repo).is_ok_and(|m| m.file_type().is_symlink());
    if is_link || is_repo(&old_repo) || old_repo.join(".git").exists() {
        classify("repo", None, old_repo, paths.repo(), &mut f);
    }
    let old_backups = paths.legacy_backups();
    match fs::symlink_metadata(&old_backups) {
        Ok(m) if m.file_type().is_symlink() => {
            if fs::canonicalize(&old_backups).ok() == fs::canonicalize(paths.backups()).ok() {
                f.compat_links.push(old_backups);
            }
        }
        Ok(m)
            if m.is_dir() && fs::read_dir(&old_backups).is_ok_and(|mut it| it.next().is_some()) =>
        {
            f.backups = Some(dm("backups", None, old_backups, paths.backups()));
        }
        _ => {}
    }
    f
}

fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '-' | '.')
}

/// Positions of `old` in `text` as a **whole path**: neither preceded nor followed
/// by a name character (`cosmic-sync-rs` does not match `cosmic-sync-rs2`).
fn path_hits<'t>(text: &'t str, old: &'t str) -> impl Iterator<Item = usize> + 't {
    text.match_indices(old).filter_map(move |(i, _)| {
        let before = text[..i].chars().next_back();
        let after = text[i + old.len()..].chars().next();
        (!before.is_some_and(is_name_char) && !after.is_some_and(is_name_char)).then_some(i)
    })
}

pub(crate) fn mentions(text: &str, old: &str) -> bool {
    path_hits(text, old).next().is_some()
}

pub(crate) fn replace_path(text: &str, old: &str, new: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut last = 0;
    for i in path_hits(text, old) {
        out.push_str(&text[last..i]);
        out.push_str(new);
        last = i + old.len();
    }
    out.push_str(&text[last..]);
    out
}

fn replace_all(text: &str, pairs: &[(String, String)]) -> String {
    pairs
        .iter()
        .fold(text.to_string(), |t, (o, n)| replace_path(&t, o, n))
}

/// Like [`replace_all`] for a `.desktop` or a systemd unit: on an
/// `Exec…=` line, a new path containing spaces is quoted
/// (otherwise the command would be split in two).
fn replace_exec_aware(text: &str, pairs: &[(String, String)]) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        if !line.trim_start().starts_with("Exec") {
            out.push_str(&replace_all(line, pairs));
            continue;
        }
        let mut cur = line.to_string();
        for (old, new) in pairs
            .iter()
            .filter(|(_, n)| n.contains(char::is_whitespace))
        {
            let mut next = String::with_capacity(cur.len());
            let mut last = 0;
            for i in path_hits(&cur, old) {
                let quoted = cur[..i].ends_with('"');
                let rest_end = cur[i + old.len()..]
                    .find(|c: char| c.is_whitespace() || c == '"')
                    .map_or(cur.len(), |k| i + old.len() + k);
                next.push_str(&cur[last..i]);
                if quoted {
                    next.push_str(new);
                    next.push_str(&cur[i + old.len()..rest_end]);
                } else {
                    next.push('"');
                    next.push_str(new);
                    next.push_str(&cur[i + old.len()..rest_end]);
                    next.push('"');
                }
                last = rest_end;
            }
            next.push_str(&cur[last..]);
            cur = next;
        }
        out.push_str(&replace_all(&cur, pairs));
    }
    out
}

fn mentions_any(text: &str, pairs: &[(String, String)]) -> bool {
    pairs.iter().any(|(o, _)| mentions(text, o))
}

fn disp(p: &Path) -> String {
    p.display().to_string()
}

fn pairs_of(moves: &[&DirMove]) -> Vec<(String, String)> {
    moves.iter().map(|m| (disp(&m.from), disp(&m.to))).collect()
}

fn script_pairs(paths: &Paths, moves: &[&DirMove]) -> Vec<(String, String)> {
    let mut v = pairs_of(moves);
    let home = disp(paths.home());
    for m in moves {
        if let Ok(rel) = m.from.strip_prefix(paths.home()) {
            v.push((format!("$HOME/{}", rel.display()), disp(&m.to)));
            v.push((format!("${{HOME}}/{}", rel.display()), disp(&m.to)));
            v.push((format!("{home}/{}", rel.display()), disp(&m.to)));
        }
    }
    v
}

/// Writes `bytes` next to `path` then renames it over it, keeping permissions;
/// follows a symlink (config file managed by a dotfiles manager).
fn write_atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let target = fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let name = target
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let tmp = target.with_file_name(format!(".{name}.relocate-{}", std::process::id()));
    let r = (|| {
        fs::write(&tmp, bytes)?;
        if let Ok(m) = fs::metadata(&target) {
            fs::set_permissions(&tmp, m.permissions())?;
        }
        fs::rename(&tmp, &target)
    })();
    if r.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    r
}

fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    let m = fs::symlink_metadata(from)?;
    let ft = m.file_type();
    if ft.is_symlink() {
        symlink(fs::read_link(from)?, to)
    } else if ft.is_dir() {
        fs::create_dir(to)?;
        for e in fs::read_dir(from)? {
            let e = e?;
            copy_tree(&e.path(), &to.join(e.file_name()))?;
        }
        fs::set_permissions(to, m.permissions())
    } else if ft.is_file() {
        fs::copy(from, to).map(|_| ())
    } else {
        Err(io::Error::other(format!(
            "special file cannot be copied: {}",
            from.display()
        )))
    }
}

/// Are the two trees identical (names, links, sizes, SHA-256)?
fn same_tree(a: &Path, b: &Path) -> Result<(), String> {
    let (ma, mb) = (
        fs::symlink_metadata(a).map_err(|e| format!("{}: {e}", a.display()))?,
        fs::symlink_metadata(b).map_err(|e| format!("{}: {e}", b.display()))?,
    );
    let (fa, fb) = (ma.file_type(), mb.file_type());
    if fa.is_symlink() || fb.is_symlink() {
        return match (fs::read_link(a), fs::read_link(b)) {
            (Ok(x), Ok(y)) if x == y => Ok(()),
            _ => Err(format!("link differs: {}", b.display())),
        };
    }
    if fa.is_dir() && fb.is_dir() {
        let names = |d: &Path| -> Result<Vec<_>, String> {
            let mut v: Vec<_> = fs::read_dir(d)
                .map_err(|e| format!("{}: {e}", d.display()))?
                .flatten()
                .map(|e| e.file_name())
                .collect();
            v.sort();
            Ok(v)
        };
        let n = names(a)?;
        if n != names(b)? {
            return Err(format!("content differs: {}", b.display()));
        }
        return n
            .iter()
            .try_for_each(|name| same_tree(&a.join(name), &b.join(name)));
    }
    if fa.is_file() && fb.is_file() {
        let (x, y) = (sha256::hex_of_file(a), sha256::hex_of_file(b));
        return match (x, y) {
            (Ok(x), Ok(y)) if x == y => Ok(()),
            _ => Err(format!("copy differs: {}", b.display())),
        };
    }
    Err(format!("type differs: {}", b.display()))
}

fn is_cross_device(e: &io::Error) -> bool {
    e.raw_os_error() == Some(18) // EXDEV
}

enum Undo {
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
struct Tx {
    undo: Vec<Undo>,
    swaps: Vec<DirMove>,
    leftovers: Vec<PathBuf>,
    rewritten: Vec<(PathBuf, Vec<(String, String)>)>,
    links: Vec<PathBuf>,
    units_changed: bool,
}

impl Relocator<'_> {
    fn now() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs())
    }

    fn rewrite_targets(&self, moves: &[&DirMove]) -> Vec<PathBuf> {
        let pairs = pairs_of(moves);
        let p = self.paths;
        let mut out: Vec<PathBuf> = Vec::new();
        let mut scan = |dir: PathBuf, ext: &[&str]| {
            let mut found: Vec<PathBuf> = fs::read_dir(&dir)
                .into_iter()
                .flatten()
                .flatten()
                .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
                .map(|e| e.path())
                .filter(|f| {
                    f.extension()
                        .and_then(|x| x.to_str())
                        .is_some_and(|x| ext.contains(&x))
                })
                .filter(|f| fs::read_to_string(f).is_ok_and(|t| mentions_any(&t, &pairs)))
                .collect();
            found.sort();
            out.extend(found);
        };
        scan(p.applications(), &["desktop"]);
        scan(p.config().join("autostart"), &["desktop"]);
        scan(p.unit_dir(), &["service", "timer", "socket", "path"]);
        for f in [p.shortcuts_file(), p.panel_file()] {
            if fs::read_to_string(&f).is_ok_and(|t| mentions_any(&t, &pairs)) {
                out.push(f);
            }
        }
        out
    }

    fn scripts_in(dir: &Path) -> Vec<PathBuf> {
        let mut v: Vec<PathBuf> = fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .filter(|e| {
                e.metadata()
                    .is_ok_and(|m| m.is_file() && m.len() <= MAX_SCRIPT)
            })
            .map(|e| e.path())
            .filter(|f| fs::read(f).is_ok_and(|b| b.starts_with(b"#!")))
            .collect();
        v.sort();
        v
    }

    fn bin_links(&self, moves: &[&DirMove]) -> Vec<(PathBuf, PathBuf, PathBuf)> {
        let pairs = pairs_of(moves);
        let mut v = Vec::new();
        for e in fs::read_dir(self.paths.bin_dir())
            .into_iter()
            .flatten()
            .flatten()
        {
            let link = e.path();
            let Ok(target) = fs::read_link(&link) else {
                continue;
            };
            let t = disp(&target);
            if mentions_any(&t, &pairs) {
                v.push((link, target.clone(), PathBuf::from(replace_all(&t, &pairs))));
            }
        }
        v.sort();
        v
    }

    fn steps(&self, found: &Found) -> Vec<String> {
        let moves: Vec<&DirMove> = found.all_moves().collect();
        let mut s = vec![format!(
            "back up first what will be rewritten into {}/<timestamp>/",
            self.paths.backups().display()
        )];
        for m in &moves {
            s.push(format!(
                "move {}: {} -> {}",
                m.label,
                m.from.display(),
                m.to.display()
            ));
            if m.label != "backups" {
                s.push(format!(
                    "  compatibility link {} -> {}",
                    m.from.display(),
                    m.to.display()
                ));
            }
        }
        for f in self.rewrite_targets(&moves) {
            s.push(format!("rewrite the paths in {}", f.display()));
        }
        for m in found.moves.iter().filter(|m| m.tool.is_some()) {
            for f in Self::scripts_in(&m.from) {
                s.push(format!(
                    "rewrite the paths in launcher {}",
                    m.to.join(f.file_name().unwrap_or_default()).display()
                ));
            }
        }
        for (link, _, new) in self.bin_links(&moves) {
            s.push(format!("link {} -> {}", link.display(), new.display()));
        }
        s.push("reload systemd (daemon-reload), without restarting any service".into());
        s.push("verify (binaries, --version, paths re-read); otherwise roll back".into());
        s
    }

    pub fn apply(&self, found: &Found, dry_run: bool) -> Report {
        let mut rep = Report {
            dry_run,
            ..Report::default()
        };
        if !found.pending() {
            rep.ok = true;
            rep.nothing_to_do = true;
            rep.warnings.extend(found.conflicts.iter().cloned());
            return rep;
        }
        rep.steps = self.steps(found);
        rep.warnings.extend(found.conflicts.iter().cloned());
        if dry_run {
            rep.ok = true;
            return rep;
        }
        let mut tx = Tx::default();
        match self.run(found, &mut tx, &mut rep) {
            Ok(()) => rep.ok = true,
            Err(e) => {
                rep.error = Some(e);
                self.rollback(&mut tx, &mut rep);
            }
        }
        rep
    }

    fn run(&self, found: &Found, tx: &mut Tx, rep: &mut Report) -> Result<(), String> {
        let moves: Vec<&DirMove> = found.all_moves().collect();
        let tool_moves: Vec<&DirMove> = found.moves.iter().collect();

        let dir = backup::new_dir(self.paths, Self::now())?;
        rep.backup = Some(disp(&dir));
        let targets = self.rewrite_targets(&moves);
        let mut scripts: Vec<PathBuf> = Vec::new();
        for m in found.moves.iter().filter(|m| m.tool.is_some()) {
            scripts.extend(Self::scripts_in(&m.from));
        }
        let mut index = String::new();
        fs::create_dir(dir.join("files")).map_err(|e| format!("{}: {e}", dir.display()))?;
        for (i, f) in targets.iter().chain(scripts.iter()).enumerate() {
            let name = f.file_name().unwrap_or_default().to_string_lossy();
            let copy = dir.join("files").join(format!("{i:03}-{name}"));
            fs::copy(f, &copy).map_err(|e| format!("backup of {}: {e}", f.display()))?;
            index += &format!("{}\t{}\n", f.display(), copy.display());
        }
        let mut moved = String::new();
        for m in &moves {
            moved += &format!("{}\t{}\n", m.from.display(), m.to.display());
        }
        fs::write(dir.join("files.tsv"), index)
            .and_then(|()| fs::write(dir.join("moves.tsv"), moved))
            .and_then(|()| fs::write(dir.join("README.txt"), README))
            .map_err(|e| format!("{}: {e}", dir.display()))?;

        for m in &tool_moves {
            self.move_dir(m, tx)?;
        }
        if let Some(b) = &found.backups {
            self.merge_backups(b, tx)?;
        }

        let pairs = pairs_of(&tool_moves);
        for f in &targets {
            let is_unit = f.starts_with(self.paths.unit_dir());
            self.rewrite(f, &pairs, tx)?;
            tx.units_changed |= is_unit;
        }
        let sp = script_pairs(self.paths, &tool_moves);
        for m in found.moves.iter().filter(|m| m.tool.is_some()) {
            for old in Self::scripts_in(&m.from) {
                let now = m.to.join(old.file_name().unwrap_or_default());
                // The old location equals the new one (rename); on copy, the copy is read.
                self.rewrite(&now, &sp, tx)?;
            }
        }
        for (link, original, new) in self.bin_links(&moves) {
            retarget(&link, &new).map_err(|e| format!("{}: {e}", link.display()))?;
            tx.undo.push(Undo::Retargeted {
                link: link.clone(),
                original,
            });
            tx.links.push(link);
        }
        if tx.units_changed {
            if let Err(e) = self.init.daemon_reload() {
                rep.warnings.push(format!("daemon-reload: {e}"));
            }
        }

        let bad = self.verify(found, tx);
        if !bad.is_empty() {
            return Err(format!("verification failed: {}", bad.join("; ")));
        }

        for m in std::mem::take(&mut tx.swaps) {
            fs::remove_dir_all(&m.from)
                .and_then(|()| symlink(&m.to, &m.from))
                .map_err(|e| format!("{}: {e}", m.from.display()))?;
        }
        for old in std::mem::take(&mut tx.leftovers) {
            let r = if fs::symlink_metadata(&old).is_ok_and(|m| m.is_dir()) {
                fs::remove_dir_all(&old)
            } else {
                fs::remove_file(&old)
            };
            if let Err(e) = r {
                rep.warnings.push(format!("{}: {e}", old.display()));
            }
        }
        if let Some(b) = &found.backups {
            if fs::read_dir(&b.from).is_ok_and(|mut it| it.next().is_none()) {
                fs::remove_dir(&b.from)
                    .and_then(|()| symlink(&b.to, &b.from))
                    .map_err(|e| format!("{}: {e}", b.from.display()))?;
                tx.undo.push(Undo::BackupsLink {
                    path: b.from.clone(),
                });
            }
        }
        rep.steps.push("tidied and verified".into());
        Ok(())
    }

    fn move_dir(&self, m: &DirMove, tx: &mut Tx) -> Result<(), String> {
        let ctx = |e: io::Error| format!("{} -> {}: {e}", m.from.display(), m.to.display());
        if let Some(parent) = m.to.parent() {
            fs::create_dir_all(parent).map_err(ctx)?;
        }
        // An empty destination left by a previous attempt would block `rename`.
        if fs::read_dir(&m.to).is_ok_and(|mut it| it.next().is_none()) {
            fs::remove_dir(&m.to).map_err(ctx)?;
        }
        let renamed = if self.force_copy {
            Err(io::Error::from_raw_os_error(18))
        } else {
            fs::rename(&m.from, &m.to)
        };
        match renamed {
            Ok(()) => {
                tx.undo.push(Undo::Renamed {
                    from: m.from.clone(),
                    to: m.to.clone(),
                });
                symlink(&m.to, &m.from).map_err(ctx)
            }
            Err(e) if is_cross_device(&e) => {
                copy_tree(&m.from, &m.to).map_err(|e| {
                    let _ = fs::remove_dir_all(&m.to);
                    ctx(e)
                })?;
                tx.undo.push(Undo::Copied { to: m.to.clone() });
                same_tree(&m.from, &m.to)?;
                tx.swaps.push(m.clone());
                Ok(())
            }
            Err(e) => Err(ctx(e)),
        }
    }

    fn merge_backups(&self, b: &DirMove, tx: &mut Tx) -> Result<(), String> {
        let mut entries: Vec<_> = fs::read_dir(&b.from)
            .map_err(|e| format!("{}: {e}", b.from.display()))?
            .flatten()
            .map(|e| e.file_name())
            .collect();
        entries.sort();
        for name in entries {
            let src = b.from.join(&name);
            let mut dst = b.to.join(&name);
            let mut n = 1;
            while fs::symlink_metadata(&dst).is_ok() {
                dst = b.to.join(format!("{}-old{n}", name.to_string_lossy()));
                n += 1;
            }
            let renamed = if self.force_copy {
                Err(io::Error::from_raw_os_error(18))
            } else {
                fs::rename(&src, &dst)
            };
            match renamed {
                Ok(()) => tx.undo.push(Undo::Entry { from: src, to: dst }),
                Err(e) if is_cross_device(&e) => {
                    copy_tree(&src, &dst).map_err(|e| {
                        let _ = fs::remove_dir_all(&dst);
                        format!("{}: {e}", src.display())
                    })?;
                    tx.undo.push(Undo::Copied { to: dst.clone() });
                    same_tree(&src, &dst)?;
                    tx.leftovers.push(src);
                }
                Err(e) => return Err(format!("{}: {e}", src.display())),
            }
        }
        Ok(())
    }

    fn rewrite(&self, path: &Path, pairs: &[(String, String)], tx: &mut Tx) -> Result<(), String> {
        let original = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
        let Ok(text) = String::from_utf8(original.clone()) else {
            return Ok(());
        };
        let exec_file = path
            .extension()
            .and_then(|x| x.to_str())
            .is_some_and(|x| matches!(x, "desktop" | "service" | "timer" | "socket" | "path"));
        let new = if exec_file {
            replace_exec_aware(&text, pairs)
        } else {
            replace_all(&text, pairs)
        };
        if new == text {
            return Ok(());
        }
        write_atomic(path, new.as_bytes()).map_err(|e| format!("{}: {e}", path.display()))?;
        tx.undo.push(Undo::Wrote {
            path: path.to_path_buf(),
            original,
        });
        tx.rewritten.push((path.to_path_buf(), pairs.to_vec()));
        Ok(())
    }

    fn verify(&self, found: &Found, tx: &Tx) -> Vec<String> {
        let mut bad = Vec::new();
        for m in &found.moves {
            if !m.to.is_dir() {
                bad.push(format!("{} missing", m.to.display()));
                continue;
            }
            let swapped = tx.swaps.iter().any(|s| s.from == m.from);
            if !swapped && fs::canonicalize(&m.from).ok() != fs::canonicalize(&m.to).ok() {
                bad.push(format!(
                    "compatibility link {} is incorrect",
                    m.from.display()
                ));
            }
            let Some(tool) = m
                .tool
                .as_deref()
                .and_then(|k| self.manifest.tools.iter().find(|t| t.key == k))
            else {
                if m.label == "repo" && !is_repo(&m.to) && !m.to.join(".git").exists() {
                    bad.push(format!("{} is no longer a repository", m.to.display()));
                }
                continue;
            };
            let Some(port) = &tool.v2 else { continue };
            for bin in std::iter::once(&port.bin).chain(&port.extra_bins) {
                let p = m.to.join(bin);
                if !is_exec(&p) {
                    bad.push(format!("binary missing or not executable: {}", p.display()));
                }
            }
            let main = m.to.join(&port.bin);
            if is_exec(&main) {
                match common::process::run(&disp(&main), &["--version"], VERSION_TIMEOUT) {
                    Ok(o) if o.ok() => {}
                    Ok(o) => bad.push(format!(
                        "{} --version: {}",
                        main.display(),
                        o.error_message()
                    )),
                    Err(e) => bad.push(format!("{} --version: {e}", main.display())),
                }
            }
        }
        for (path, pairs) in &tx.rewritten {
            match fs::read_to_string(path) {
                Ok(t) if !mentions_any(&t, pairs) => {}
                Ok(_) => bad.push(format!("old path still present in {}", path.display())),
                Err(e) => bad.push(format!("{}: {e}", path.display())),
            }
        }
        for l in &tx.links {
            if !l.exists() {
                bad.push(format!("broken link: {}", l.display()));
            }
        }
        bad
    }

    fn rollback(&self, tx: &mut Tx, rep: &mut Report) {
        rep.rolled_back = true;
        let mut warn = |what: String, r: io::Result<()>| {
            if let Err(e) = r {
                rep.warnings.push(format!("rollback: {what}: {e}"));
            }
        };
        while let Some(u) = tx.undo.pop() {
            match u {
                Undo::Wrote { path, original } => {
                    warn(disp(&path), write_atomic(&path, &original));
                }
                Undo::Retargeted { link, original } => {
                    warn(disp(&link), retarget(&link, &original));
                }
                Undo::Renamed { from, to } => {
                    if fs::symlink_metadata(&from).is_ok_and(|m| m.file_type().is_symlink()) {
                        let _ = fs::remove_file(&from);
                    }
                    warn(disp(&from), fs::rename(&to, &from));
                }
                Undo::Copied { to } => {
                    warn(
                        disp(&to),
                        fs::remove_dir_all(&to).or_else(|_| fs::remove_file(&to)),
                    );
                }
                Undo::Entry { from, to } => warn(disp(&from), fs::rename(&to, &from)),
                Undo::BackupsLink { path } => {
                    let _ = fs::remove_file(&path);
                    warn(disp(&path), fs::create_dir(&path));
                }
            }
        }
        if rep.warnings.iter().any(|w| w.starts_with("rollback")) {
            rep.warnings.push(format!(
                "some items could not be restored: see the backup {}",
                rep.backup.as_deref().unwrap_or("?")
            ));
        }
        if tx.units_changed {
            let _ = self.init.daemon_reload();
        }
    }

    pub fn finish(&self, dry_run: bool, procs: &dyn crate::footprint::ProcTable) -> Report {
        let found = detect(self.paths, self.manifest);
        let mut rep = Report {
            dry_run,
            ..Report::default()
        };
        if found.pending() {
            rep.error = Some(
                "the installation is not tidied yet: first run \"cosmic-pop-manager relocate\""
                    .into(),
            );
            return rep;
        }
        if found.compat_links.is_empty() {
            rep.ok = true;
            rep.nothing_to_do = true;
            return rep;
        }
        let olds: Vec<(String, String)> = found
            .compat_links
            .iter()
            .map(|l| (disp(l), String::new()))
            .collect();
        let mut users: Vec<String> = Vec::new();
        let fakes: Vec<DirMove> = found
            .compat_links
            .iter()
            .map(|l| dm("", None, l.clone(), PathBuf::new()))
            .collect();
        let refs: Vec<&DirMove> = fakes.iter().collect();
        users.extend(
            self.rewrite_targets(&refs)
                .into_iter()
                .map(|f| format!("{} still mentions the old path", f.display())),
        );
        users.extend(
            self.bin_links(&refs)
                .into_iter()
                .map(|(l, _, _)| format!("link {} still points to the old path", l.display())),
        );
        for d in self
            .manifest
            .tools
            .iter()
            .filter_map(|t| self.paths.tool_dir(t, crate::manifest::Gen::V2))
        {
            for s in Self::scripts_in(&d) {
                if fs::read_to_string(&s).is_ok_and(|t| mentions_any(&t, &olds)) {
                    users.push(format!("{} still mentions the old path", s.display()));
                }
            }
        }
        let me = procs.protected();
        for p in procs.all() {
            if !me.contains(&p.pid) && p.argv.iter().any(|a| mentions_any(a, &olds)) {
                users.push(format!(
                    "process {} ({}) still uses the old path",
                    p.pid,
                    p.describe()
                ));
            }
        }
        if !users.is_empty() {
            rep.error = Some(format!(
                "the compatibility links are still in use: {}",
                users.join(" ; ")
            ));
            return rep;
        }
        for l in &found.compat_links {
            rep.steps
                .push(format!("remove compatibility link {}", l.display()));
            if !dry_run {
                if let Err(e) = fs::remove_file(l) {
                    rep.warnings.push(format!("{}: {e}", l.display()));
                }
            }
        }
        rep.ok = rep.warnings.is_empty();
        rep
    }
}

/// Points the link `link` at `target` (new link + `rename`: never missing).
fn retarget(link: &Path, target: &Path) -> io::Result<()> {
    let tmp = link.with_file_name(format!(
        ".{}.relocate-{}",
        link.file_name().unwrap_or_default().to_string_lossy(),
        std::process::id()
    ));
    let _ = fs::remove_file(&tmp);
    symlink(target, &tmp)?;
    fs::rename(&tmp, link).inspect_err(|_| {
        let _ = fs::remove_file(&tmp);
    })
}

const README: &str = "\
Backup made by \"cosmic-pop-manager relocate\" before tidying into ~/pop-tools.

  files/       copy of each rewritten file (.desktop, units, COSMIC shortcuts,
               launchers); files.tsv gives their original location
  moves.tsv    moved directories: old location <TAB> new

Rolling back by hand:
  1. put each file of files/ back in place (cp);
  2. for each line of moves.tsv: remove the link left at the old location
     then  mv <new> <old>;
  3. systemctl --user daemon-reload.
Tool settings (~/.config/<tool>) were not touched.
";

fn print_human(out: &mut dyn Write, r: &Report, finish: bool) -> io::Result<()> {
    if r.nothing_to_do {
        let msg = if finish {
            "No compatibility link to remove."
        } else {
            "Nothing to tidy: everything is already in ~/pop-tools."
        };
        writeln!(out, "{msg}")?;
    }
    for s in &r.steps {
        writeln!(out, "  - {s}")?;
    }
    if let Some(b) = &r.backup {
        writeln!(out, "Backup: {b}")?;
    }
    for w in &r.warnings {
        writeln!(out, "  ! {w}")?;
    }
    if let Some(e) = &r.error {
        writeln!(out, "Failure: {e}")?;
        if r.rolled_back {
            writeln!(out, "Rolled back: the installation is as before.")?;
        }
    } else if r.ok && !finish && !r.dry_run && !r.nothing_to_do && !r.steps.is_empty() {
        writeln!(
            out,
            "Done. No service was restarted and no process interrupted;\n\
             compatibility links remain at the old location. Once you have\n\
             restarted your applications (or your session): cosmic-pop-manager relocate --finish"
        )?;
    }
    Ok(())
}

pub fn run(
    ctx: &Ctx,
    opts: &Opts,
    loaded: &Loaded,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let r = Relocator {
        paths: &ctx.paths,
        init: ctx.init,
        manifest: &loaded.manifest,
        force_copy: false,
    };
    let report = if opts.finish {
        r.finish(opts.dry_run, ctx.procs)
    } else {
        let found = detect(&ctx.paths, &loaded.manifest);
        if found.pending() && !opts.dry_run && !opts.yes {
            if opts.json || !io::stdin().is_terminal() {
                let _ = writeln!(
                    err,
                    "cosmic-pop-manager: relocate moves directories: rerun with --yes to confirm (or --dry-run to preview)"
                );
                return 1;
            }
            let _ = writeln!(
                out,
                "What will be tidied into {}:",
                ctx.paths.tools_home().display()
            );
            for line in found.describe() {
                let _ = writeln!(out, "  - {line}");
            }
            let _ = writeln!(
                out,
                "Nothing is deleted before verification; services are not restarted."
            );
            if !confirm(out) {
                let _ = writeln!(out, "Cancelled, nothing was modified.");
                return 1;
            }
        }
        r.apply(&found, opts.dry_run)
    };
    let res = if opts.json {
        serde_json::to_writer_pretty(&mut *out, &report)
            .map_err(io::Error::other)
            .and_then(|()| writeln!(out))
    } else {
        print_human(out, &report, opts.finish)
    };
    if let Err(e) = res {
        if e.kind() != io::ErrorKind::BrokenPipe {
            let _ = writeln!(err, "cosmic-pop-manager: {e}");
            return 1;
        }
    }
    i32::from(!report.ok)
}

/// Offers to tidy before `update` when the old layout
/// is detected. `Some(true)`: tidied (reload the repository); `Some(false)`:
/// nothing done, continue; `None`: tidying failed, stop.
pub fn offer_before(
    ctx: &Ctx,
    opts: &Opts,
    loaded: &Loaded,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> Option<bool> {
    if opts.dry_run || (opts.json && !opts.yes) {
        return Some(false);
    }
    let found = detect(&ctx.paths, &loaded.manifest);
    if !found.pending() {
        return Some(false);
    }
    let _ = writeln!(
        out,
        "Old layout detected (directories under ~/.local/share): {} item(s) to tidy into {}.",
        found.all_moves().count(),
        ctx.paths.tools_home().display()
    );
    let go = opts.yes
        || (io::stdin().is_terminal() && {
            for line in found.describe() {
                let _ = writeln!(out, "  - {line}");
            }
            let _ = write!(out, "Tidy now? ");
            confirm(out)
        });
    if !go {
        let _ = writeln!(
            out,
            "Not tidied: run \"cosmic-pop-manager relocate\" (new installations already go into ~/pop-tools)."
        );
        return Some(false);
    }
    let yes = Opts {
        yes: true,
        json: opts.json,
        repo: opts.repo.clone(),
        ..Opts::default()
    };
    (run(ctx, &yes, loaded, out, err) == 0).then_some(true)
}

fn is_exec(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

fn confirm(out: &mut dyn Write) -> bool {
    let stdin = io::stdin();
    if !stdin.is_terminal() {
        return false;
    }
    let _ = write!(out, "Continue? [y/N] ");
    let _ = out.flush();
    let mut line = String::new();
    stdin.read_line(&mut line).is_ok() && matches!(line.trim().to_lowercase().as_str(), "y" | "yes")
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
