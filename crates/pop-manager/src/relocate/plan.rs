use super::*;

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

pub(super) fn classify(label: &str, tool: Option<&str>, from: PathBuf, to: PathBuf, f: &mut Found) {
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

pub(super) fn dm(label: &str, tool: Option<&str>, from: PathBuf, to: PathBuf) -> DirMove {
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

impl Relocator<'_> {
    pub(super) fn rewrite_targets(&self, moves: &[&DirMove]) -> Vec<PathBuf> {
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

    pub(super) fn scripts_in(dir: &Path) -> Vec<PathBuf> {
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

    pub(super) fn bin_links(&self, moves: &[&DirMove]) -> Vec<(PathBuf, PathBuf, PathBuf)> {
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

    pub(super) fn steps(&self, found: &Found) -> Vec<String> {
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
}
