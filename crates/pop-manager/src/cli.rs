//! Tool names typed by the user are only used to **choose** a manifest entry
//! ([`Manifest::resolve`]); they are never interpolated into a command.
//! Launched commands are run as argv, without a shell ([`crate::runner`]).

use crate::exec::{Executor, Outcome, PlanReport};
use crate::footprint::ProcTable;
use crate::init::Init;
use crate::manifest::{Manifest, Tool};
use crate::paths::Paths;
use crate::plan::{Plan, Skipped};
use crate::release::{Release, ReleaseError, ReleaseSource};
use crate::repo::Repo;
use crate::runner::Runner;
use crate::source::{Availability, BinarySource, Chain, Host, LocalBinaries, NoBinaries};
use crate::state::{InstallState, Probe, ToolStatus};
use serde::Serialize;
use std::io::Write;
use std::path::PathBuf;

pub const USAGE: &str = "\
Usage: cosmic-pop-manager [options] <command>

Commands:
  list                      all tools and their state
  status [tool]             details of one tool, or of all
  install <tool>            install
  update [tool]             reinstall what is installed and outdated
  remove <tool>             remove (settings kept)
  relocate                  tidy an installation made before ~/pop-tools (directories
                            ~/.local/share/<name>-rs, clone, backups) into ~/pop-tools;
                            backs up first, verifies, rolls back if needed;
                            leaves compatibility links (--finish removes them)

Options:
  --force                   update: reinstall even if up to date
  --yes, -y                 relocate: confirm without asking
  --finish                  relocate: remove the compatibility links left
                            at the old location, if nothing uses them anymore
  --check                   list, status: also query the latest GitHub release
  --offline                 do not contact GitHub (releases): local binaries only
  -n, --dry-run             describe what would be done, without running anything
  --json                    JSON output (for the interface and scripts)
  --repo <dir>              repository root (otherwise POP_MANAGER_REPO, the
                            binary's tree, then ~/pop-tools/repo)
  -h, --help                this help
  -V, --version             version

Binaries come, absent a local binary, from the repository's latest GitHub
release (authenticated \"gh\" CLI): each file is verified against its published
SHA-256 sum before any installation.

Everything is installed in ~/pop-tools (or $POP_TOOLS_HOME): apps/<tool>/, repo/, backups/.
\"update\" offers \"relocate\" when the old layout is detected.
Exit codes: 0 success, 1 failure, 2 usage error.
";

#[derive(Debug, PartialEq, Eq)]
pub struct UsageError(pub String);

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Opts {
    pub json: bool,
    pub dry_run: bool,
    pub repo: Option<PathBuf>,
    pub force: bool,
    pub check: bool,
    pub offline: bool,
    pub yes: bool,
    pub finish: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Command {
    List,
    Status(Option<String>),
    Install(String),
    Update(Option<String>),
    Remove(String),
    Relocate,
    Help,
    Version,
}

pub fn parse(args: &[String]) -> Result<(Opts, Command), UsageError> {
    let mut opts = Opts::default();
    let mut pos: Vec<&str> = Vec::new();
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--json" => opts.json = true,
            "-n" | "--dry-run" => opts.dry_run = true,
            "--force" => opts.force = true,
            "--check" => opts.check = true,
            "--offline" => opts.offline = true,
            "-y" | "--yes" => opts.yes = true,
            "--finish" => opts.finish = true,
            "--repo" => {
                let v = it
                    .next()
                    .ok_or_else(|| UsageError("--repo expects a directory".into()))?;
                opts.repo = Some(PathBuf::from(v));
            }
            "-h" | "--help" => return Ok((opts, Command::Help)),
            "-V" | "--version" => return Ok((opts, Command::Version)),
            s if s.starts_with('-') => return Err(UsageError(format!("unknown option: {s}"))),
            s => pos.push(s),
        }
    }
    let too_many = |c: &str| UsageError(format!("too many arguments for \"{c}\""));
    let need_tool = |c: &str| UsageError(format!("\"{c}\" expects a tool name"));
    let cmd = match pos.as_slice() {
        [] => return Err(UsageError("missing command".into())),
        ["list"] => Command::List,
        ["status"] => Command::Status(None),
        ["status", t] => Command::Status(Some((*t).into())),
        ["relocate"] => Command::Relocate,
        ["update"] => Command::Update(None),
        ["update", t] => Command::Update(Some((*t).into())),
        ["install", t] => Command::Install((*t).into()),
        ["remove", t] => Command::Remove((*t).into()),
        [c @ ("install" | "remove"), ..] if pos.len() == 1 => return Err(need_tool(c)),
        [c @ ("list" | "status" | "update" | "install" | "remove" | "relocate"), ..] => {
            return Err(too_many(c))
        }
        [c, ..] => return Err(UsageError(format!("unknown command: {c}"))),
    };
    Ok((opts, cmd))
}

pub struct Ctx<'a> {
    pub paths: Paths,
    pub host: Host,
    pub init: &'a dyn Init,
    pub runner: &'a dyn Runner,
    pub source: Option<&'a dyn BinarySource>,
    pub procs: &'a dyn ProcTable,
    pub releases: bool,
    pub env_repo: Option<PathBuf>,
    pub exe: Option<PathBuf>,
}

pub struct Loaded {
    pub repo: Option<Repo>,
    pub manifest: Manifest,
}

pub fn load(ctx: &Ctx, opts: &Opts) -> Result<Loaded, String> {
    let repo = Repo::locate(
        opts.repo.as_deref(),
        ctx.env_repo.as_deref(),
        ctx.exe.as_deref(),
        &ctx.paths,
    )?;
    let manifest = match &repo {
        Some(r) => r.manifest().map_err(|e| e.to_string())?,
        None => Manifest::embedded(),
    };
    Ok(Loaded { repo, manifest })
}

fn find<'m>(manifest: &'m Manifest, name: &str) -> Result<&'m Tool, String> {
    manifest
        .resolve(name)
        .ok_or_else(|| format!("unknown tool: {name} (see \"cosmic-pop-manager list\")"))
}

#[derive(Serialize)]
struct Listing<'a> {
    repo: Option<String>,
    tools: &'a [ToolStatus],
}

fn state_label(s: &InstallState) -> String {
    if !s.installed {
        return "not installed".into();
    }
    let mut out = String::from("installed");
    if let Some(v) = &s.version {
        out.push(' ');
        out.push_str(v);
    }
    if s.outdated {
        match &s.available_version {
            Some(a) => out.push_str(&format!(" → {a}")),
            None => out.push_str(" (update)"),
        }
    }
    out
}

fn print_list(
    out: &mut dyn Write,
    repo: &Option<Repo>,
    tools: &[ToolStatus],
) -> std::io::Result<()> {
    match repo {
        Some(r) => writeln!(out, "Repository: {}", r.root.display())?,
        None => writeln!(
            out,
            "Repository: not found (built-in catalogue; installation not possible)"
        )?,
    }
    writeln!(out)?;
    for t in tools {
        writeln!(out, "  {:<14} {}", t.key, state_label(&t.state))?;
    }
    Ok(())
}

fn print_status(out: &mut dyn Write, t: &ToolStatus) -> std::io::Result<()> {
    writeln!(out, "{} ({})", t.name, t.key)?;
    writeln!(out, "  {}", t.description)?;
    let s = &t.state;
    writeln!(out, "  {}", state_label(s))?;
    for u in &s.units {
        writeln!(
            out,
            "      unit {}: {}{}",
            u.name,
            if u.enabled { "enabled" } else { "disabled" },
            if u.active { ", started" } else { "" }
        )?;
    }
    if let Some(a) = &s.availability {
        writeln!(out, "      installation: {}", a.describe())?;
    }
    Ok(())
}

fn write_json<T: Serialize>(out: &mut dyn Write, v: &T) -> std::io::Result<()> {
    serde_json::to_writer_pretty(&mut *out, v).map_err(std::io::Error::other)?;
    writeln!(out)
}

struct Io<'a> {
    out: &'a mut dyn Write,
    err: &'a mut dyn Write,
}

impl Io<'_> {
    fn fail(&mut self, msg: &str) -> i32 {
        let _ = writeln!(self.err, "cosmic-pop-manager: {msg}");
        1
    }

    /// A write to a closed pipe (`| head`) is not an error.
    fn done(&mut self, r: std::io::Result<()>) -> i32 {
        match r {
            Ok(()) => 0,
            Err(e) if e.kind() == std::io::ErrorKind::BrokenPipe => 0,
            Err(e) => self.fail(&e.to_string()),
        }
    }
}

pub fn run(ctx: &Ctx, opts: &Opts, cmd: &Command, out: &mut dyn Write, err: &mut dyn Write) -> i32 {
    let mut io = Io { out, err };
    match cmd {
        Command::Help => {
            let r = write!(io.out, "{USAGE}");
            return io.done(r);
        }
        Command::Version => {
            let r = writeln!(io.out, "cosmic-pop-manager {}", env!("CARGO_PKG_VERSION"));
            return io.done(r);
        }
        _ => {}
    }
    let loaded = match load(ctx, opts) {
        Ok(l) => l,
        Err(e) => return io.fail(&e),
    };
    let is_action = matches!(
        cmd,
        Command::Install(_) | Command::Update(_) | Command::Remove(_)
    );
    let wants_release = matches!(cmd, Command::Install(_) | Command::Update(_))
        || (opts.check && matches!(cmd, Command::List | Command::Status(_)));
    let loaded = if matches!(cmd, Command::Update(_)) {
        match crate::relocate::offer_before(ctx, opts, &loaded, io.out, io.err) {
            None => return 1,
            Some(false) => loaded,
            Some(true) => match load(ctx, opts) {
                Ok(l) => l,
                Err(e) => return io.fail(&e),
            },
        }
    } else {
        loaded
    };
    if matches!(cmd, Command::Relocate) {
        return crate::relocate::run(ctx, opts, &loaded, io.out, io.err);
    }
    let lookup = if wants_release {
        lookup_release(ctx, opts)
    } else {
        Lookup {
            release: None,
            error: None,
        }
    };
    if let (Some(e), false) = (&lookup.error, opts.json) {
        let _ = writeln!(
            io.err,
            "cosmic-pop-manager: GitHub release unavailable: {e}"
        );
    }
    if is_action {
        return run_action(ctx, opts, cmd, &loaded, &lookup, &mut io);
    }
    let meta = lookup.release.as_ref().map(ReleaseSource::metadata);
    with_probe_release(
        ctx,
        &loaded,
        meta.as_ref().map(|s| s as &dyn BinarySource),
        |probe| {
            let m = &loaded.manifest;
            match cmd {
                Command::List | Command::Status(None) => {
                    let tools = probe.all(m);
                    let r = if opts.json {
                        let repo = loaded.repo.as_ref().map(|r| r.root.display().to_string());
                        write_json(
                            io.out,
                            &Listing {
                                repo,
                                tools: &tools,
                            },
                        )
                    } else if matches!(cmd, Command::List) {
                        print_list(io.out, &loaded.repo, &tools)
                    } else {
                        tools.iter().try_for_each(|t| print_status(io.out, t))
                    };
                    io.done(r)
                }
                Command::Status(Some(name)) => match find(m, name) {
                    Ok(tool) => {
                        let st = probe.tool(tool);
                        let r = if opts.json {
                            write_json(io.out, &st)
                        } else {
                            print_status(io.out, &st)
                        };
                        io.done(r)
                    }
                    Err(e) => io.fail(&e),
                },
                _ => unreachable!("action or help command handled above"),
            }
        },
    )
}

fn release_bins(probe: &Probe, m: &Manifest, plans: &[Plan]) -> Vec<String> {
    let mut bins = Vec::new();
    for p in plans {
        let Some(tool) = m.tools.iter().find(|t| t.key == p.tool) else {
            continue;
        };
        let pending = probe
            .tool(tool)
            .state
            .availability
            .is_some_and(|a| matches!(a, Availability::Release { .. }));
        if pending {
            bins.extend(tool.port.all_bins().map(str::to_string));
        }
    }
    bins
}

fn run_action(
    ctx: &Ctx,
    opts: &Opts,
    cmd: &Command,
    loaded: &Loaded,
    lookup: &Lookup,
    io: &mut Io,
) -> i32 {
    let m = &loaded.manifest;
    let meta = lookup.release.as_ref().map(ReleaseSource::metadata);
    let (mut planned, needed) = with_probe_release(
        ctx,
        loaded,
        meta.as_ref().map(|s| s as &dyn BinarySource),
        |probe| {
            let planned = plan_command(probe, m, opts, cmd);
            let needed = match &planned {
                Ok(Planned { plans, .. }) if !opts.dry_run => release_bins(probe, m, plans),
                _ => Vec::new(),
            };
            (planned, needed)
        },
    );
    if let (Some(rel), false) = (&lookup.release, needed.is_empty()) {
        let mut log = |l: &str| {
            if !opts.json {
                let _ = write!(io.out, "    | {l}");
            }
        };
        match rel.fetch(ctx.runner, &needed, &mut log) {
            Ok(dir) => {
                let src = ReleaseSource::verified(rel, &dir);
                planned = with_probe_release(ctx, loaded, Some(&src), |probe| {
                    plan_command(probe, m, opts, cmd)
                });
            }
            Err(e) if opts.json => {
                return emit_json(io, opts, Vec::new(), Vec::new(), vec![e.to_string()])
            }
            Err(e) => return io.fail(&e.to_string()),
        }
    }
    let planned = planned.map_err(|e| match &lookup.error {
        Some(re) if e.contains("no release binary") => format!("{e}\n  release: {re}"),
        _ => e,
    });
    act(ctx, opts, io, planned)
}

pub fn with_probe<R>(ctx: &Ctx, loaded: &Loaded, f: impl FnOnce(&Probe) -> R) -> R {
    with_probe_release(ctx, loaded, None, f)
}

pub fn with_probe_release<R>(
    ctx: &Ctx,
    loaded: &Loaded,
    release: Option<&dyn BinarySource>,
    f: impl FnOnce(&Probe) -> R,
) -> R {
    let local = loaded.repo.as_ref().map(|repo| LocalBinaries { repo });
    let base: &dyn BinarySource = ctx
        .source
        .or(local.as_ref().map(|l| l as &dyn BinarySource))
        .unwrap_or(&NoBinaries);
    let chain = Chain(std::iter::once(base).chain(release).collect());
    let probe = Probe {
        paths: &ctx.paths,
        repo: loaded.repo.as_ref(),
        init: ctx.init,
        host: &ctx.host,
        source: &chain,
    };
    f(&probe)
}

pub struct Lookup {
    pub release: Option<Release>,
    pub error: Option<ReleaseError>,
}

pub fn lookup_release(ctx: &Ctx, opts: &Opts) -> Lookup {
    if !ctx.releases || opts.offline {
        return Lookup {
            release: None,
            error: None,
        };
    }
    match Release::latest(ctx.runner, &ctx.paths, &ctx.host.arch, &mut |_| {}) {
        Ok(r) => Lookup {
            release: Some(r),
            error: None,
        },
        Err(e) => Lookup {
            release: None,
            error: Some(e),
        },
    }
}

pub fn plan_command(
    probe: &Probe,
    m: &Manifest,
    opts: &Opts,
    cmd: &Command,
) -> Result<Planned, String> {
    match cmd {
        Command::Install(name) => {
            let tool = find(m, name)?;
            let plan = probe.plan_install(tool).map_err(|e| e.0)?;
            Ok(Planned {
                plans: vec![plan],
                skipped: Vec::new(),
                errors: Vec::new(),
            })
        }
        Command::Update(name) => {
            let only = name.as_deref().map(|n| find(m, n)).transpose()?;
            let (plans, skipped, errors) = probe.plan_update(m, only, opts.force);
            Ok(Planned {
                plans,
                skipped,
                errors,
            })
        }
        Command::Remove(name) => {
            let tool = find(m, name)?;
            let plan = probe.plan_remove(m, tool).map_err(|e| e.0)?;
            Ok(Planned {
                plans: vec![plan],
                skipped: Vec::new(),
                errors: Vec::new(),
            })
        }
        _ => Err("this command does not produce a plan".into()),
    }
}

pub struct Planned {
    plans: Vec<Plan>,
    skipped: Vec<Skipped>,
    errors: Vec<String>,
}

fn act(ctx: &Ctx, opts: &Opts, io: &mut Io, planned: Result<Planned, String>) -> i32 {
    let Planned {
        plans,
        skipped,
        errors,
    } = match planned {
        Ok(p) => p,
        Err(e) if opts.json => return emit_json(io, opts, Vec::new(), Vec::new(), vec![e]),
        Err(e) => return io.fail(&e),
    };
    let exec = Executor {
        paths: &ctx.paths,
        init: ctx.init,
        runner: ctx.runner,
    };
    let mut reports: Vec<PlanReport> = Vec::new();
    for plan in &plans {
        if !opts.json {
            let _ = print_plan_header(io.out, plan, opts.dry_run);
        }
        let report = if opts.dry_run {
            Executor::dry(plan)
        } else {
            let mut sink = |l: &str| {
                if !opts.json {
                    let _ = writeln!(io.out, "    | {l}");
                }
            };
            exec.execute(plan, &mut sink)
        };
        if !opts.json {
            let _ = print_plan_result(io.out, &report);
        }
        reports.push(report);
    }
    if opts.json {
        return emit_json(io, opts, reports, skipped, errors);
    }
    if plans.is_empty() && errors.is_empty() {
        let _ = writeln!(io.out, "Nothing to do.");
    }
    for s in &skipped {
        let _ = writeln!(io.out, "  {}: {}", s.tool, s.reason);
    }
    for e in &errors {
        let _ = writeln!(io.err, "cosmic-pop-manager: {e}");
    }
    i32::from(!errors.is_empty() || reports.iter().any(|r| !r.ok))
}

fn emit_json(
    io: &mut Io,
    opts: &Opts,
    plans: Vec<PlanReport>,
    skipped: Vec<Skipped>,
    errors: Vec<String>,
) -> i32 {
    let ok = errors.is_empty() && plans.iter().all(|p| p.ok);
    let outcome = Outcome {
        dry_run: opts.dry_run,
        ok,
        plans,
        skipped,
        errors,
    };
    let r = write_json(io.out, &outcome);
    let code = io.done(r);
    if code == 0 && !ok {
        1
    } else {
        code
    }
}

fn print_plan_header(out: &mut dyn Write, plan: &Plan, dry: bool) -> std::io::Result<()> {
    let tag = if dry {
        "   [simulation: nothing is run]"
    } else {
        ""
    };
    writeln!(out, "==> {}: {}{tag}", plan.tool, plan.action)?;
    for n in &plan.notes {
        writeln!(out, "    note: {n}")?;
    }
    Ok(())
}

fn print_plan_result(out: &mut dyn Write, r: &PlanReport) -> std::io::Result<()> {
    if !r.executed {
        if r.plan.steps.is_empty() {
            writeln!(out, "    (no steps)")?;
        }
        for s in &r.plan.steps {
            writeln!(out, "    - {}", s.describe())?;
        }
        return Ok(());
    }
    for (step, res) in r.plan.steps.iter().zip(&r.results) {
        match (&res.ok, &res.message) {
            (true, _) => writeln!(out, "    ✓ {}", step.describe())?,
            (false, m) => writeln!(
                out,
                "    ! {}: {}",
                step.describe(),
                m.as_deref().unwrap_or("failure")
            )?,
        }
    }
    writeln!(out, "    {}", if r.ok { "done ✓" } else { "failure" })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(args: &[&str]) -> Result<(Opts, Command), UsageError> {
        parse(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>())
    }

    #[test]
    fn parses_commands_and_options_anywhere() {
        assert_eq!(p(&["list"]).unwrap().1, Command::List);
        let (o, c) = p(&["--json", "status", "sync", "--repo", "/r"]).unwrap();
        assert!(o.json);
        assert_eq!(o.repo.as_deref(), Some(std::path::Path::new("/r")));
        assert_eq!(c, Command::Status(Some("sync".into())));
        assert_eq!(p(&["status"]).unwrap().1, Command::Status(None));
        assert_eq!(p(&["-h"]).unwrap().1, Command::Help);
        let (o, c) = p(&["install", "sync", "-n"]).unwrap();
        assert!(o.dry_run);
        assert_eq!(c, Command::Install("sync".into()));
        assert_eq!(p(&["update"]).unwrap().1, Command::Update(None));
        assert!(p(&["update", "x", "--force"]).unwrap().0.force);
    }

    #[test]
    fn rejects_bad_usage() {
        for bad in [
            &[][..],
            &["nope"],
            &["list", "x"],
            &["--zzz", "list"],
            &["--repo"],
            &["status", "a", "b"],
            &["install"],
            &["remove"],
            &["switch", "x", "v1"],
            &["install", "x", "--v1"],
            &["install", "x", "y"],
        ] {
            assert!(p(bad).is_err(), "{bad:?}");
        }
    }
}
