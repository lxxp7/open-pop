use super::*;

impl Relocator<'_> {
    pub(super) fn verify(&self, found: &Found, tx: &Tx) -> Vec<String> {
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

    pub(super) fn rollback(&self, tx: &mut Tx, rep: &mut Report) {
        rep.rolled_back = true;
        let mut warn = |what: String, r: io::Result<()>| {
            if let Err(e) = r {
                rep.warnings.push(format!("rollback: {what}: {e}"));
            }
        };
        while let Some(u) = tx.undo.pop() {
            match u {
                Undo::Wrote { path, original } => {
                    warn(disp(&path), common::fs::write_atomic(&path, &original));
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
}
