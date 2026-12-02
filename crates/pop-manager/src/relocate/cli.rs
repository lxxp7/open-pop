use super::*;

pub(super) fn print_human(out: &mut dyn Write, r: &Report, finish: bool) -> io::Result<()> {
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

pub(super) fn confirm(out: &mut dyn Write) -> bool {
    let stdin = io::stdin();
    if !stdin.is_terminal() {
        return false;
    }
    let _ = write!(out, "Continue? [y/N] ");
    let _ = out.flush();
    let mut line = String::new();
    stdin.read_line(&mut line).is_ok() && matches!(line.trim().to_lowercase().as_str(), "y" | "yes")
}
