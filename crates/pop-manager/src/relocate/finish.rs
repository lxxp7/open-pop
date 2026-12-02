use super::*;

impl Relocator<'_> {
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
