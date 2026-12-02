use super::*;

pub(super) const README: &str = "\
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

impl Relocator<'_> {
    pub(super) fn now() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs())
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

    pub(super) fn run(&self, found: &Found, tx: &mut Tx, rep: &mut Report) -> Result<(), String> {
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

    pub(super) fn move_dir(&self, m: &DirMove, tx: &mut Tx) -> Result<(), String> {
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

    pub(super) fn merge_backups(&self, b: &DirMove, tx: &mut Tx) -> Result<(), String> {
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

    pub(super) fn rewrite(
        &self,
        path: &Path,
        pairs: &[(String, String)],
        tx: &mut Tx,
    ) -> Result<(), String> {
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
        common::fs::write_atomic(path, new.as_bytes())
            .map_err(|e| format!("{}: {e}", path.display()))?;
        tx.undo.push(Undo::Wrote {
            path: path.to_path_buf(),
            original,
        });
        tx.rewritten.push((path.to_path_buf(), pairs.to_vec()));
        Ok(())
    }
}
