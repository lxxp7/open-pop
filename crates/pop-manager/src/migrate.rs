//! A failure before v1 is deleted undoes what the v2 install touched outside the tool
//! (v1 units re-enabled, shortcut and panel files restored as they were):
//! v1 is intact. Rerunning the command resumes where it stopped;
//! once v1 is gone, it answers "already migrated".
//!
//! The command never touches the session by itself (no
//! `pkill cosmic-panel`): it tells the user to log in again.

use crate::backup;
use crate::cli;
use crate::cli::{Ctx, Loaded, Lookup, Opts};
use crate::exec::{Executor, PlanReport};
use crate::footprint::{self, Footprint, UnitSnapshot};
use crate::manifest::{Gen, Manifest, RustPort, Tool};
use crate::paths::Paths;
use crate::plan::{primary_units, Plan, Step, UnitOp};
use crate::release::ReleaseSource;
use crate::source::{Availability, BinarySource};
use crate::state::Probe;
use common::ron_bindings::scan_bindings;
use serde::Serialize;
use std::fs;
use std::io::{IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::time::Duration;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SuperState {
    Rs,
    RsOldPlace,
    V1,
    Native,
    Absent,
    Other(String),
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum MenuState {
    Rs,
    RsOldPlace,
    OldMenu,
    Replaceable,
    Absent,
    Other(String),
    Unknown,
}

struct Launchers {
    rs: String,
    rs_menu: String,
    rs_old: String,
    rs_menu_old: String,
    v1: String,
    v1_legacy: String,
}

fn launchers(tool: &Tool, port: &RustPort, paths: &Paths) -> Option<Launchers> {
    let v1 = tool.v1.as_ref()?;
    let v1_dir = paths.share().join(&v1.install_dir);
    let rs_dir = paths.app_dir(&tool.key);
    let old_dir = paths.legacy_app_dir(&port.install_dir);
    Some(Launchers {
        rs: rs_dir.join("organizer-launch.sh").display().to_string(),
        rs_menu: rs_dir.join("menu-launch.sh").display().to_string(),
        rs_old: old_dir.join("organizer-launch.sh").display().to_string(),
        rs_menu_old: old_dir.join("menu-launch.sh").display().to_string(),
        v1: v1_dir.join("organizer-launch.sh").display().to_string(),
        v1_legacy: format!(
            "env ORGANIZER_APPLET=1 python3 {}",
            v1_dir.join("main.py").display()
        ),
    })
}

fn read_bindings(text: Option<&str>, l: &Launchers) -> (SuperState, MenuState) {
    let Some((list, _)) = text.and_then(scan_bindings) else {
        return (SuperState::Unknown, MenuState::Unknown);
    };
    let sup = match list.iter().find(|b| b.is_super_alone()) {
        None => SuperState::Absent,
        Some(b) => match b.spawn_arg() {
            Some(a) if a == l.rs => SuperState::Rs,
            Some(a) if a == l.rs_old => SuperState::RsOldPlace,
            Some(a) if a == l.v1 || a == l.v1_legacy => SuperState::V1,
            _ if b.action.trim() == "System(AppLibrary)" => SuperState::Native,
            _ => SuperState::Other(b.action.clone()),
        },
    };
    let menu = match list.iter().find(|b| b.is_super_space()) {
        None => MenuState::Absent,
        Some(b) => match b.spawn_arg() {
            Some(a) if a == l.rs_menu => MenuState::Rs,
            Some(a) if a == l.rs_menu_old => MenuState::RsOldPlace,
            Some(a) if a.ends_with("cosmic-app-menu/app-menu-launch.sh") => MenuState::OldMenu,
            _ if b.action.trim() == "System(InputSourceSwitch)" => MenuState::Replaceable,
            _ => MenuState::Other(b.action.clone()),
        },
    };
    (sup, menu)
}

fn supports_panel(tool: &Tool) -> bool {
    matches!(
        tool.key.as_str(),
        "organizer" | "tablet-mode" | "update-center"
    )
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Expect {
    desktop: bool,
    settings_desktop: bool,
    daemon: bool,
    super_rs: bool,
    menu_rs: bool,
    panel: bool,
}

struct Item<'m> {
    tool: &'m Tool,
    port: &'m RustPort,
    v1: Footprint,
    args: Vec<&'static str>,
    expect: Expect,
    notes: Vec<String>,
    conformant: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Planned,
    Migrated,
    AlreadyMigrated,
    NotInstalled,
    KeptV1,
    StaysV1,
    Failed,
}

#[derive(Clone, Debug, Serialize)]
pub struct ToolReport {
    pub tool: String,
    pub status: Status,
    pub args: Vec<String>,
    pub steps: Vec<String>,
    pub notes: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stage: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl ToolReport {
    fn new(tool: &Tool, status: Status) -> ToolReport {
        ToolReport {
            tool: tool.key.clone(),
            status,
            args: Vec::new(),
            steps: Vec::new(),
            notes: Vec::new(),
            stage: None,
            error: None,
        }
    }

    fn failed(mut self, stage: &'static str, error: String) -> ToolReport {
        self.status = Status::Failed;
        self.stage = Some(stage);
        self.error = Some(error);
        self
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct Report {
    pub dry_run: bool,
    pub ok: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub backup: Option<String>,
    pub tools: Vec<ToolReport>,
}

const VERSION_TIMEOUT: Duration = Duration::from_secs(15);
const TERM_GRACE: Duration = Duration::from_secs(3);

pub(crate) fn is_exec(p: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt;
    fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

struct Snapshot {
    shortcuts: Option<String>,
    panel: Option<String>,
    v1_units: Vec<UnitSnapshot>,
    v2_units: Vec<UnitSnapshot>,
}

impl Item<'_> {
    fn keeps_v1(&self) -> bool {
        !self.expect.daemon
    }
}

struct Migration<'a> {
    ctx: &'a Ctx<'a>,
    opts: &'a Opts,
    loaded: &'a Loaded,
    manifest: &'a Manifest,
    lookup: &'a Lookup,
    bin_dir: Option<PathBuf>,
}

impl<'a> Migration<'a> {
    fn exec(&self) -> Executor<'a> {
        Executor {
            paths: &self.ctx.paths,
            init: self.ctx.init,
            runner: self.ctx.runner,
        }
    }

    fn scan(&self, tool: &Tool) -> Footprint {
        footprint::scan(
            &self.ctx.paths,
            self.manifest,
            tool,
            self.ctx.init,
            self.ctx.procs,
        )
    }

    fn with_probe<R>(&self, f: impl FnOnce(&Probe) -> R) -> R {
        let src = self.lookup.release.as_ref().map(|r| match &self.bin_dir {
            Some(d) => ReleaseSource::verified(r, d),
            None => ReleaseSource::metadata(r),
        });
        cli::with_probe_release(
            self.ctx,
            self.loaded,
            src.as_ref().map(|s| s as &dyn BinarySource),
            f,
        )
    }

    fn v2_dir(&self, tool: &Tool) -> PathBuf {
        self.ctx.paths.app_dir(&tool.key)
    }

    fn wanted_version(&self, port: &RustPort) -> Option<String> {
        self.lookup
            .release
            .as_ref()
            .and_then(|r| r.version_of(&port.bin))
            .map(str::to_string)
    }

    fn assess<'m>(&self, tool: &'m Tool, port: &'m RustPort, v1: Footprint) -> Item<'m> {
        let paths = &self.ctx.paths;
        let mut args: Vec<&'static str> = Vec::new();
        let mut expect = Expect {
            desktop: true,
            daemon: true,
            ..Expect::default()
        };
        let mut notes = Vec::new();
        if tool.key == "widgets" {
            // The Rust daemon's rendering has not been compared on screen with the Python
            // daemon's: by default the Rust settings are installed and the v1
            // daemon (and its configuration) is left in place.
            expect.settings_desktop = true;
            if self.opts.with_widgets_daemon {
                expect.desktop = !v1.desktops.is_empty();
                if expect.desktop {
                    args.push("--launcher");
                }
            } else {
                expect.daemon = false;
                expect.desktop = false;
                args.push("--settings-only");
                notes.push(
                    "the Python widgets daemon stays in place (--with-widgets-daemon to replace it with the Rust daemon)"
                        .into(),
                );
            }
        }
        if supports_panel(tool) {
            let v2_there = footprint::v2_panel_id(tool)
                .is_some_and(|id| common::panel::is_present(&paths.panel_file(), &id));
            if v1.panel || v2_there {
                args.push("--panel");
                expect.panel = true;
            }
        }
        if let (true, Some(l)) = (tool.key == "organizer", launchers(tool, port, paths)) {
            let text = fs::read_to_string(paths.shortcuts_file()).ok();
            let (sup, menu) = read_bindings(text.as_deref(), &l);
            match &sup {
                SuperState::Rs => expect.super_rs = true,
                SuperState::V1
                | SuperState::RsOldPlace
                | SuperState::Native
                | SuperState::Absent => {
                    args.push("--super");
                    expect.super_rs = true;
                }
                SuperState::Other(a) => notes.push(format!(
                    "Super is bound to \"{a}\": unchanged (cosmic-app-organizer shortcut add to replace it)"
                )),
                SuperState::Unknown => notes.push(
                    "COSMIC shortcuts file missing or unreadable: Super and Super+Space not set"
                        .into(),
                ),
            }
            match &menu {
                MenuState::Rs => expect.menu_rs = true,
                MenuState::OldMenu
                | MenuState::RsOldPlace
                | MenuState::Replaceable
                | MenuState::Absent => {
                    args.push("--menu");
                    expect.menu_rs = true;
                }
                MenuState::Other(a) => notes.push(format!(
                    "Super+Space is already bound to \"{a}\": unchanged (remove this shortcut to get the system menu)"
                )),
                MenuState::Unknown => {}
            }
            if menu == MenuState::OldMenu {
                notes.push(
                    "the entry of the old cosmic-app-menu is replaced (its directory is kept)"
                        .into(),
                );
            }
        }
        args.sort_by_key(|a| match *a {
            "--gui" | "--panel" => 0,
            "--super" => 1,
            _ => 2,
        });
        let mut item = Item {
            tool,
            port,
            v1,
            args,
            expect,
            notes,
            conformant: false,
        };
        item.conformant = self.v2_dir(tool).join(&port.bin).is_file()
            && self.version_is_current(&item)
            && self.verify(&item).is_empty();
        item
    }

    fn version_is_current(&self, item: &Item) -> bool {
        let marker = fs::read_to_string(self.v2_dir(item.tool).join("VERSION"))
            .ok()
            .map(|s| s.trim().to_string());
        match (self.wanted_version(item.port), marker) {
            (Some(w), Some(m)) => w == m,
            (Some(_), None) => false,
            (None, _) => true,
        }
    }

    /// Empty list = verified. Files are **re-read**, nothing is assumed.
    fn verify(&self, item: &Item) -> Vec<String> {
        let paths = &self.ctx.paths;
        let (tool, port) = (item.tool, item.port);
        let mut bad = Vec::new();
        let bin = self.v2_dir(tool).join(&port.bin);
        if !is_exec(&bin) {
            bad.push(format!(
                "binary missing or not executable: {}",
                bin.display()
            ));
        } else {
            let arg = bin.display().to_string();
            match common::process::run(&arg, &["--version"], VERSION_TIMEOUT) {
                Ok(o) if o.ok() && !o.stdout.trim().is_empty() => {}
                Ok(o) => bad.push(format!(
                    "{} --version does not answer correctly ({})",
                    bin.display(),
                    o.error_message()
                )),
                Err(e) => bad.push(format!("{} --version: {e}", bin.display())),
            }
        }
        let desktop = paths
            .applications()
            .join(format!("{}.desktop", port.desktop_prefix));
        if item.expect.desktop && !desktop.is_file() {
            bad.push(format!("launcher missing: {}", desktop.display()));
        }
        if item.expect.settings_desktop {
            let d = paths
                .applications()
                .join(format!("{}.Settings.desktop", port.desktop_prefix));
            if !d.is_file() {
                bad.push(format!("settings launcher missing: {}", d.display()));
            }
        }
        for u in primary_units(&port.services)
            .into_iter()
            .filter(|_| item.expect.daemon)
        {
            if !paths.unit_dir().join(u).is_file() {
                bad.push(format!("unit {u} not installed"));
            } else if !self.ctx.init.is_enabled(u) {
                bad.push(format!("unit {u} not enabled"));
            }
        }
        for u in port.conflicts.iter().filter(|_| item.expect.daemon) {
            if paths.unit_dir().join(u).is_file()
                && (self.ctx.init.is_enabled(u) || self.ctx.init.is_active(u))
            {
                bad.push(format!("v1 unit {u} is still active (duplicate with v2)"));
            }
        }
        if item.expect.panel {
            let id = footprint::v2_panel_id(tool).unwrap_or_default();
            if !common::panel::is_present(&paths.panel_file(), &id) {
                bad.push(format!("button {id} missing from the top bar"));
            }
            let d = paths
                .applications()
                .join(format!("{}.PanelButton.desktop", port.desktop_prefix));
            if !d.is_file() {
                bad.push(format!("button launcher missing: {}", d.display()));
            }
        }
        if item.expect.super_rs || item.expect.menu_rs {
            let l = launchers(tool, port, paths);
            let text = fs::read_to_string(paths.shortcuts_file()).ok();
            if let Some(l) = l {
                let (sup, menu) = read_bindings(text.as_deref(), &l);
                if item.expect.super_rs {
                    if sup != SuperState::Rs {
                        bad.push("the Super key does not launch the Rust organizer (shortcuts file re-read)".into());
                    }
                    if !is_exec(Path::new(&l.rs)) {
                        bad.push(format!("launcher missing or not executable: {}", l.rs));
                    }
                }
                if item.expect.menu_rs {
                    if menu != MenuState::Rs {
                        bad.push("Super+Space does not launch the Rust system menu (shortcuts file re-read)".into());
                    }
                    if !is_exec(Path::new(&l.rs_menu)) {
                        bad.push(format!("launcher missing or not executable: {}", l.rs_menu));
                    }
                }
            }
        }
        bad
    }

    fn snapshot(&self, item: &Item) -> Snapshot {
        let paths = &self.ctx.paths;
        let units = |names: &[String]| -> Vec<UnitSnapshot> {
            names
                .iter()
                .map(|u| UnitSnapshot {
                    name: u.clone(),
                    enabled: self.ctx.init.is_enabled(u),
                    active: self.ctx.init.is_active(u),
                })
                .collect()
        };
        Snapshot {
            shortcuts: fs::read_to_string(paths.shortcuts_file()).ok(),
            panel: fs::read_to_string(paths.panel_file()).ok(),
            v1_units: units(item.tool.v1.as_ref().map_or(&[][..], |l| &l.services[..])),
            v2_units: units(&item.port.services),
        }
    }

    fn rollback(&self, snap: &Snapshot, log: &mut Vec<String>) {
        let paths = &self.ctx.paths;
        for (path, before) in [
            (paths.shortcuts_file(), &snap.shortcuts),
            (paths.panel_file(), &snap.panel),
        ] {
            if let Some(text) = before {
                if fs::read_to_string(&path).ok().as_deref() != Some(text) {
                    match common::panel::write_atomic(&path, text) {
                        Ok(()) => log.push(format!("restored: {}", path.display())),
                        Err(e) => log.push(format!("cannot restore {}: {e}", path.display())),
                    }
                }
            }
        }
        for u in &snap.v2_units {
            if !u.enabled && !u.active && paths.unit_dir().join(&u.name).is_file() {
                let _ = self.ctx.init.disable_now(&u.name);
            }
        }
        for u in &snap.v1_units {
            if (u.enabled || u.active)
                && !(self.ctx.init.is_enabled(&u.name) && self.ctx.init.is_active(&u.name))
            {
                match self.ctx.init.enable_now(&u.name) {
                    Ok(()) => log.push(format!("re-enabled: {}", u.name)),
                    Err(e) => log.push(format!("cannot re-enable {}: {e}", u.name)),
                }
            }
        }
    }

    fn install_plan(&self, item: &Item) -> Result<Plan, String> {
        self.with_probe(|probe| {
            probe
                .plan_install_with(item.tool, Gen::V2, &item.args)
                .map_err(|e| e.0)
        })
    }

    fn availability(&self, item: &Item) -> Availability {
        self.with_probe(|probe| {
            probe
                .tool(item.tool)
                .v2
                .and_then(|s| s.availability)
                .unwrap_or(Availability::Unavailable)
        })
    }

    fn describe(&self, item: &Item) -> Vec<String> {
        let mut out = Vec::new();
        if item.conformant {
            out.push("v2 is already installed and verified: no reinstallation".to_string());
        } else {
            out.push(match self.availability(item) {
                Availability::Release { tag, .. } => format!(
                    "install v2 (binary from release {tag}, SHA-256 verified) with the crate installer{}",
                    args_suffix(&item.args)
                ),
                a => format!(
                    "install v2 ({}) with the crate installer{}",
                    a.describe(),
                    args_suffix(&item.args)
                ),
            });
        }
        out.push(
            "verify: binary (--version), launchers, units, button and shortcuts re-read from the files"
                .to_string(),
        );
        if item.keeps_v1() {
            out.push("the Python version is kept".to_string());
        } else {
            out.extend(
                item.v1
                    .describe()
                    .into_iter()
                    .map(|d| format!("remove v1: {d}")),
            );
        }
        out
    }

    /// Removes the v1 of `item` (v2 is already verified). Independent, idempotent
    /// steps: an interrupted run can be resumed.
    fn remove_v1(
        &self,
        item: &Item,
        notes: &mut Vec<String>,
        sink: &mut dyn FnMut(&str),
    ) -> Result<(), String> {
        let paths = &self.ctx.paths;
        let exec = self.exec();
        let run = |steps: Vec<Step>, sink: &mut dyn FnMut(&str)| -> Result<(), String> {
            if steps.is_empty() {
                return Ok(());
            }
            let plan = Plan {
                tool: item.tool.key.clone(),
                action: "migrate",
                gen: Gen::V1,
                steps,
                notes: Vec::new(),
            };
            let report = exec.execute(&plan, sink);
            let failures = failures(&plan, &report);
            if failures.is_empty() {
                Ok(())
            } else {
                Err(failures.join(" ; "))
            }
        };
        let fp = self.scan(item.tool);
        let mut steps = Vec::new();
        for u in &fp.units {
            steps.push(Step::Unit {
                op: UnitOp::Disable,
                unit: u.name.clone(),
                required: false,
            });
            steps.push(Step::RemoveFile {
                path: paths.unit_dir().join(&u.name),
            });
        }
        if !fp.units.is_empty() {
            steps.push(Step::DaemonReload);
        }
        run(steps, sink)?;
        // 2. Resident processes: collected **after** the units are stopped, by exact
        //    path, stopped by number with SIGTERM.
        let procs = self.scan(item.tool).procs;
        let steps = procs
            .iter()
            .map(|p| Step::Terminate {
                pid: p.pid,
                what: p.describe(),
            })
            .collect();
        run(steps, sink)?;
        let deadline = std::time::Instant::now() + TERM_GRACE;
        while procs.iter().any(|p| self.ctx.procs.alive(p.pid))
            && std::time::Instant::now() < deadline
        {
            std::thread::sleep(Duration::from_millis(100));
        }
        for p in procs.iter().filter(|p| self.ctx.procs.alive(p.pid)) {
            notes.push(format!(
                "process {} ({}) is still running: close it by hand",
                p.pid,
                p.describe()
            ));
        }
        let fp = self.scan(item.tool);
        let mut steps = Vec::new();
        if fp.panel {
            if let Some(id) = footprint::v1_panel_id(item.tool) {
                steps.push(Step::PanelRemove {
                    file: paths.panel_file(),
                    applet: id,
                });
            }
        }
        steps.extend(
            fp.desktops
                .iter()
                .map(|p| Step::RemoveFile { path: p.clone() }),
        );
        steps.extend(fp.files.iter().map(|p| {
            if fs::symlink_metadata(p).is_ok_and(|m| m.is_dir()) {
                Step::RemoveDir { path: p.clone() }
            } else {
                Step::RemoveFile { path: p.clone() }
            }
        }));
        if let Some(d) = &fp.dir {
            steps.push(Step::RemoveDir { path: d.clone() });
        }
        run(steps, sink)?;
        let left = self.scan(item.tool);
        let left: Vec<String> = Footprint {
            procs: Vec::new(),
            ..left
        }
        .describe();
        if left.is_empty() {
            Ok(())
        } else {
            Err(format!("v1 leftovers remain: {}", left.join(", ")))
        }
    }

    fn migrate_item(&self, item: &Item, sink: &mut dyn FnMut(&str)) -> ToolReport {
        let mut rep = ToolReport::new(item.tool, Status::Migrated);
        rep.args = item.args.iter().map(|a| a.to_string()).collect();
        rep.notes = item.notes.clone();
        let snap = self.snapshot(item);
        let mut undo = Vec::new();
        if item.conformant {
            rep.steps
                .push("v2 already installed and verified: reinstallation skipped".into());
        } else {
            let plan = match self.install_plan(item) {
                Ok(p) => p,
                Err(e) => return rep.failed("installation", e),
            };
            rep.notes.extend(plan.notes.iter().cloned());
            let report = self.exec().execute(&plan, sink);
            if !report.ok {
                let why = failures(&plan, &report)
                    .into_iter()
                    .next()
                    .unwrap_or_else(|| "failure".into());
                self.rollback(&snap, &mut undo);
                rep.notes.extend(undo);
                return rep.failed("installing v2", why);
            }
            rep.steps.push("v2 installed".into());
        }
        let problems = self.verify(item);
        if !problems.is_empty() {
            self.rollback(&snap, &mut undo);
            rep.notes.extend(undo);
            return rep.failed("verifying v2", problems.join("; "));
        }
        rep.steps.push("v2 verified".into());
        if item.keeps_v1() {
            rep.status = Status::KeptV1;
            rep.steps.push("v1 kept".into());
            return rep;
        }
        match self.remove_v1(item, &mut rep.notes, sink) {
            Ok(()) => {
                rep.steps.push("v1 removed".into());
                rep
            }
            Err(e) => rep.failed("removing v1", format!("{e} (rerun the command to resume)")),
        }
    }
}

fn failures(plan: &Plan, report: &PlanReport) -> Vec<String> {
    plan.steps
        .iter()
        .zip(&report.results)
        .filter(|(_, r)| !r.ok)
        .map(|(s, r)| {
            format!(
                "{}: {}",
                s.describe(),
                r.message.as_deref().unwrap_or("failure")
            )
        })
        .collect()
}

fn args_suffix(args: &[&str]) -> String {
    if args.is_empty() {
        String::new()
    } else {
        format!(" ({})", args.join(" "))
    }
}

pub(crate) fn confirm(out: &mut dyn Write) -> bool {
    let stdin = std::io::stdin();
    if !stdin.is_terminal() {
        return false;
    }
    let _ = write!(out, "Continue? [y/N] ");
    let _ = out.flush();
    let mut line = String::new();
    stdin.read_line(&mut line).is_ok() && matches!(line.trim().to_lowercase().as_str(), "y" | "yes")
}

fn ordered(manifest: &Manifest) -> Vec<&Tool> {
    let mut v: Vec<&Tool> = manifest.tools.iter().collect();
    v.sort_by_key(|t| t.key == "pop-manager");
    v
}

fn print_report_human(out: &mut dyn Write, r: &Report) -> std::io::Result<()> {
    for t in &r.tools {
        match t.status {
            Status::Planned => {
                writeln!(out, "  * {}", t.tool)?;
                for s in &t.steps {
                    writeln!(out, "      - {s}")?;
                }
                for n in &t.notes {
                    writeln!(out, "      note: {n}")?;
                }
            }
            Status::Migrated => {
                writeln!(out, "  ✓ {}: migrated (v1 removed)", t.tool)?;
                for n in &t.notes {
                    writeln!(out, "      note: {n}")?;
                }
            }
            Status::AlreadyMigrated => writeln!(out, "  = {}: already migrated", t.tool)?,
            Status::KeptV1 => {
                writeln!(out, "  = {}: v2 installed, Python version kept", t.tool)?;
                for n in &t.notes {
                    writeln!(out, "      note: {n}")?;
                }
            }
            Status::NotInstalled => {}
            Status::StaysV1 => writeln!(out, "  · {}: no Rust version, stays on v1", t.tool)?,
            Status::Failed => {
                writeln!(
                    out,
                    "  ! {}: failure ({}): {}",
                    t.tool,
                    t.stage.unwrap_or("?"),
                    t.error.as_deref().unwrap_or("")
                )?;
                for n in &t.notes {
                    writeln!(out, "      note: {n}")?;
                }
            }
        }
    }
    Ok(())
}

pub fn pending(ctx: &Ctx, manifest: &Manifest) -> Vec<String> {
    manifest
        .tools
        .iter()
        .filter(|t| t.v1.is_some() && t.v2.is_some())
        .filter(|t| footprint::scan(&ctx.paths, manifest, t, ctx.init, ctx.procs).present())
        .map(|t| t.key.clone())
        .collect()
}

pub fn run(
    ctx: &Ctx,
    opts: &Opts,
    loaded: &Loaded,
    lookup: &Lookup,
    out: &mut dyn Write,
    err: &mut dyn Write,
) -> i32 {
    let fail = |err: &mut dyn Write, msg: &str| {
        let _ = writeln!(err, "cosmic-pop-manager: {msg}");
        1
    };
    if loaded.repo.is_none() {
        return fail(
            err,
            "repository not found: the migration needs its installers (clone it into \
             ~/.local/share/pop-manager/repo or pass --repo)",
        );
    }
    let manifest = &loaded.manifest;
    let only = match opts.only.as_deref().map(|n| {
        manifest
            .resolve(n)
            .map(|(t, _)| t.key.clone())
            .ok_or_else(|| format!("unknown tool: {n} (see \"cosmic-pop-manager list\")"))
    }) {
        Some(Err(e)) => return fail(err, &e),
        Some(Ok(k)) => Some(k),
        None => None,
    };
    let mut mig = Migration {
        ctx,
        opts,
        loaded,
        manifest,
        lookup,
        bin_dir: None,
    };

    let mut reports: Vec<ToolReport> = Vec::new();
    let mut items: Vec<Item> = Vec::new();
    for tool in ordered(manifest)
        .into_iter()
        .filter(|t| only.as_ref().is_none_or(|k| *k == t.key))
    {
        let Some(v1) = &tool.v1 else { continue };
        let installed_v1 = ctx.paths.share().join(&v1.install_dir).is_dir();
        let Some(port) = &tool.v2 else {
            if installed_v1 {
                reports.push(ToolReport::new(tool, Status::StaysV1));
            }
            continue;
        };
        let fp = mig.scan(tool);
        if fp.present() {
            let item = mig.assess(tool, port, fp);
            if item.keeps_v1() && item.conformant {
                let mut r = ToolReport::new(tool, Status::KeptV1);
                r.notes = item.notes;
                reports.push(r);
            } else {
                items.push(item);
            }
        } else if ctx.paths.app_dir(&tool.key).is_dir()
            || ctx.paths.legacy_app_dir(&port.install_dir).is_dir()
        {
            reports.push(ToolReport::new(tool, Status::AlreadyMigrated));
        }
    }

    // Preparation: where to find each missing v2's binary? A tool with
    // no possible binary is dropped here, before any modification.
    let mut prep_failed: Vec<ToolReport> = Vec::new();
    let mut fetch: Vec<String> = Vec::new();
    items.retain(|item| {
        if item.conformant {
            return true;
        }
        match mig.availability(item) {
            Availability::Release { .. } => {
                fetch.extend(item.port.all_bins().map(str::to_string));
                true
            }
            Availability::Unavailable => {
                let mut why =
                    "no v2 binary: neither local, nor in a GitHub release, nor cargo".to_string();
                if let Some(e) = &lookup.error {
                    why += &format!(" ({e})");
                }
                prep_failed
                    .push(ToolReport::new(item.tool, Status::Failed).failed("preparation", why));
                false
            }
            _ => true,
        }
    });

    let planned: Vec<ToolReport> = items
        .iter()
        .map(|item| {
            let mut r = ToolReport::new(item.tool, Status::Planned);
            r.args = item.args.iter().map(|a| a.to_string()).collect();
            r.steps = mig.describe(item);
            r.notes = item.notes.clone();
            r
        })
        .collect();
    let dry = opts.dry_run;
    if !opts.json {
        let tag = if dry {
            "   [simulation: nothing is run]"
        } else {
            ""
        };
        let _ = writeln!(out, "==> Migration v1 -> v2{tag}");
        if items.is_empty() && prep_failed.is_empty() && reports.is_empty() {
            let _ = writeln!(out, "  Nothing to migrate: no Python version installed.");
        }
        let _ = print_report_human(
            out,
            &Report {
                dry_run: dry,
                ok: true,
                backup: None,
                tools: planned.clone(),
            },
        );
    }
    let finish = |out: &mut dyn Write, mut tools: Vec<ToolReport>, backup: Option<String>| -> i32 {
        let ok = tools.iter().all(|t| t.status != Status::Failed);
        let report = Report {
            dry_run: dry,
            ok,
            backup,
            tools: std::mem::take(&mut tools),
        };
        if opts.json {
            let _ = serde_json::to_writer_pretty(&mut *out, &report);
            let _ = writeln!(out);
        } else {
            let _ = print_report_human(
                out,
                &Report {
                    tools: report
                        .tools
                        .iter()
                        .filter(|t| t.status != Status::Planned)
                        .cloned()
                        .collect(),
                    ..report.clone()
                },
            );
        }
        i32::from(!ok)
    };
    if items.is_empty() {
        let mut all = reports;
        all.extend(prep_failed);
        return finish(out, all, None);
    }
    if dry {
        let mut all = planned;
        all.extend(reports);
        all.extend(prep_failed);
        return finish(out, all, None);
    }

    if !opts.yes {
        if opts.json || !std::io::stdin().is_terminal() {
            return fail(err, "the migration deletes v1: rerun with --yes to confirm");
        }
        let _ = writeln!(
            out,
            "\nFor each tool above: v2 is installed and verified, then v1 is DELETED.\n\
             Your settings are kept; a backup of the shortcuts and the panel is made in {}.",
            ctx.paths.backups().display()
        );
        if !confirm(out) {
            let _ = writeln!(out, "Cancelled, nothing was modified.");
            return 1;
        }
    }

    // 4. Download and verify (network first: nothing is touched yet).
    if !fetch.is_empty() {
        let Some(rel) = lookup.release.as_ref() else {
            return fail(err, "v2 binaries not found and no usable release");
        };
        let mut log = |l: &str| {
            if !opts.json {
                let _ = write!(out, "    | {l}");
            }
        };
        match rel.fetch(ctx.runner, &fetch, &mut log) {
            Ok(d) => {
                mig.bin_dir = Some(d);
            }
            Err(e) => return fail(err, &format!("{e}\nNothing was modified: v1 is intact.")),
        }
    }

    let units: Vec<UnitSnapshot> = items.iter().flat_map(|i| i.v1.units.clone()).collect();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let names: Vec<String> = items.iter().map(|i| i.tool.key.clone()).collect();
    let backup = match backup::create(&ctx.paths, &names, &units, now) {
        Ok(d) => d,
        Err(e) => return fail(err, &format!("cannot back up, nothing was modified: {e}")),
    };
    if !opts.json {
        let _ = writeln!(out, "Backup: {}", backup.display());
    }

    let mut done: Vec<ToolReport> = reports;
    for item in &items {
        if !opts.json {
            let _ = writeln!(out, "==> {}", item.tool.name);
        }
        let mut sink = |l: &str| {
            if !opts.json {
                let _ = writeln!(out, "    | {l}");
            }
        };
        done.push(mig.migrate_item(item, &mut sink));
    }
    done.extend(prep_failed);
    let code = finish(out, done, Some(backup.display().to_string()));
    if !opts.json && code == 0 {
        let _ = writeln!(
            out,
            "\nDone. Log out and back in (or restart cosmic-panel) for the panel and shortcuts to take effect."
        );
    }
    code
}

#[cfg(test)]
mod tests {
    use super::*;

    fn l() -> Launchers {
        Launchers {
            rs: "/s/org-rs/organizer-launch.sh".into(),
            rs_menu: "/s/org-rs/menu-launch.sh".into(),
            rs_old: "/s/old-rs/organizer-launch.sh".into(),
            rs_menu_old: "/s/old-rs/menu-launch.sh".into(),
            v1: "/s/org/organizer-launch.sh".into(),
            v1_legacy: "env ORGANIZER_APPLET=1 python3 /s/org/main.py".into(),
        }
    }

    fn entry(key: Option<&str>, action: &str) -> String {
        let key = key.map_or(String::new(), |k| format!("        key: \"{k}\",\n"));
        format!(
            "    (\n        modifiers: [\n            Super,\n        ],\n{key}    ): {action},\n"
        )
    }

    #[test]
    fn super_states() {
        let case =
            |action: &str| read_bindings(Some(&format!("{{\n{}}}\n", entry(None, action))), &l()).0;
        assert_eq!(
            case("Spawn(\"/s/org-rs/organizer-launch.sh\")"),
            SuperState::Rs
        );
        assert_eq!(
            case("Spawn(\"/s/org/organizer-launch.sh\")"),
            SuperState::V1
        );
        assert_eq!(
            case("Spawn(\"env ORGANIZER_APPLET=1 python3 /s/org/main.py\")"),
            SuperState::V1
        );
        assert_eq!(case("System(AppLibrary)"), SuperState::Native);
        assert_eq!(
            case("Spawn(\"rofi\")"),
            SuperState::Other("Spawn(\"rofi\")".into())
        );
        assert_eq!(read_bindings(Some("{}"), &l()).0, SuperState::Absent);
        assert_eq!(read_bindings(None, &l()).0, SuperState::Unknown);
        assert_eq!(read_bindings(Some("not RON"), &l()).1, MenuState::Unknown);
    }

    #[test]
    fn menu_states_ignore_super_alone_entries() {
        let case = |action: &str| {
            let text = format!(
                "{{\n{}{}}}\n",
                entry(None, "System(AppLibrary)"),
                entry(Some("space"), action)
            );
            read_bindings(Some(&text), &l()).1
        };
        assert_eq!(case("Spawn(\"/s/org-rs/menu-launch.sh\")"), MenuState::Rs);
        assert_eq!(
            case("Spawn(\"/h/.local/share/cosmic-app-menu/app-menu-launch.sh\")"),
            MenuState::OldMenu
        );
        assert_eq!(case("System(InputSourceSwitch)"), MenuState::Replaceable);
        assert!(matches!(case("Spawn(\"x\")"), MenuState::Other(_)));
        assert_eq!(
            read_bindings(
                Some(&format!("{{\n{}}}\n", entry(None, "System(AppLibrary)"))),
                &l()
            )
            .1,
            MenuState::Absent
        );
    }
}
