//! - v1 is **never deleted** by installing or switching to
//!   v2: its units are only disabled and stopped; `switch v1`
//!   undoes that;
//! - only one daemon at a time: installing or activating a generation stops
//!   the other one's units if they are running.

use crate::manifest::{Gen, Manifest, Tool};
use crate::runner::Cmd;
use crate::source::Availability;
use crate::state::{Probe, ToolStatus};
use serde::Serialize;
use std::fmt;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum UnitOp {
    Disable,
    Enable,
    Restart,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Step {
    Run {
        cmd: Cmd,
    },
    Unit {
        op: UnitOp,
        unit: String,
        required: bool,
    },
    DaemonReload,
    RemoveDir {
        path: PathBuf,
    },
    RemoveFile {
        path: PathBuf,
    },
    /// Records the published version in the `VERSION` marker (the binary comes
    /// from a release whose version may differ from the clone's `Cargo.toml`).
    SetVersion {
        path: PathBuf,
        version: String,
    },
    /// Sends SIGTERM to process `pid` (`kill -TERM <pid>`); `what` describes
    /// the executable for the user. Never a pattern search.
    Terminate {
        pid: u32,
        what: String,
    },
    PanelRemove {
        file: PathBuf,
        applet: String,
    },
}

impl Step {
    pub fn describe(&self) -> String {
        match self {
            Step::Run { cmd } => format!("run: {}", cmd.display()),
            Step::Unit { op, unit, .. } => match op {
                UnitOp::Disable => format!("disable and stop unit {unit}"),
                UnitOp::Enable => format!("enable and start unit {unit}"),
                UnitOp::Restart => format!("restart unit {unit}"),
            },
            Step::DaemonReload => "reload systemd (daemon-reload)".to_string(),
            Step::RemoveDir { path } => format!("remove directory {}", path.display()),
            Step::RemoveFile { path } => format!("remove {}", path.display()),
            Step::SetVersion { path, version } => {
                format!("record version {version} in {}", path.display())
            }
            Step::Terminate { pid, what } => format!("stop process {pid} ({what})"),
            Step::PanelRemove { file, applet } => {
                format!("remove button {applet} from {}", file.display())
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Plan {
    pub tool: String,
    pub action: &'static str,
    pub gen: Gen,
    pub steps: Vec<Step>,
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlanError(pub String);

impl fmt::Display for PlanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PlanError {}

type Res<T> = Result<T, PlanError>;

fn refuse<T>(msg: impl Into<String>) -> Res<T> {
    Err(PlanError(msg.into()))
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Skipped {
    pub tool: String,
    pub gen: Gen,
    pub reason: String,
}

/// Units to enable: a `.service` triggered by a `.timer` of the same name is
/// not enabled itself (the check would run immediately).
pub fn primary_units(services: &[String]) -> Vec<&String> {
    services
        .iter()
        .filter(|u| {
            u.strip_suffix(".service")
                .is_none_or(|stem| !services.iter().any(|t| t == &format!("{stem}.timer")))
        })
        .collect()
}

/// Does `name` (a file of `~/.local/share/applications`) belong to `prefix`?
///
/// True for `<prefix>.desktop` and `<prefix>.<something>` (e.g. `<prefix>.PanelButton.desktop`),
/// unless it belongs to a more specific prefix of another tool (`nested`,
/// typically `<prefix>.rs` for the Rust port).
pub fn owns_desktop(name: &str, prefix: &str, nested: &[&str]) -> bool {
    if name != format!("{prefix}.desktop") && !name.starts_with(&format!("{prefix}.")) {
        return false;
    }
    !nested
        .iter()
        .any(|o| name == format!("{o}.desktop") || name.starts_with(&format!("{o}.")))
}

pub(crate) fn nested_prefixes<'m>(manifest: &'m Manifest, prefix: &str) -> Vec<&'m str> {
    let dotted = format!("{prefix}.");
    manifest
        .tools
        .iter()
        .flat_map(|t| {
            Gen::ALL
                .into_iter()
                .filter_map(move |g| t.desktop_prefix(g))
        })
        .filter(|p| p.starts_with(&dotted))
        .collect()
}

impl Probe<'_> {
    fn require_repo(&self) -> Res<&crate::repo::Repo> {
        self.repo.ok_or_else(|| {
            PlanError(
                "repository not found: pass --repo <dir>, set POP_MANAGER_REPO or clone it \
                 into ~/pop-tools/repo"
                    .into(),
            )
        })
    }

    fn installer(&self, tool: &Tool, g: Gen, args: &[&str]) -> Res<(PathBuf, Cmd)> {
        let rel = tool
            .installer_rel(g)
            .ok_or_else(|| PlanError(format!("{} has no {g} version", tool.key)))?;
        let script = self.require_repo()?.file(&rel);
        if !script.is_file() {
            return refuse(format!("installer not found: {}", script.display()));
        }
        let mut argv = vec!["bash".to_string(), script.display().to_string()];
        argv.extend(args.iter().map(|a| a.to_string()));
        let cwd = script.parent().map(Path::to_path_buf);
        Ok((
            script,
            Cmd {
                argv,
                cwd,
                env: Vec::new(),
            },
        ))
    }

    fn stop_running(
        &self,
        tool: &Tool,
        g: Gen,
        why: &str,
        steps: &mut Vec<Step>,
        notes: &mut Vec<String>,
    ) {
        let running: Vec<&String> = tool
            .services(g)
            .iter()
            .filter(|u| self.paths.unit_dir().join(u).is_file())
            .filter(|u| self.init.is_enabled(u) || self.init.is_active(u))
            .collect();
        for u in &running {
            steps.push(Step::Unit {
                op: UnitOp::Disable,
                unit: (*u).clone(),
                required: false,
            });
        }
        if !running.is_empty() {
            notes.push(format!(
                "{why}: {g} units disabled ({}), files kept — `switch {} {g}` re-enables them",
                running
                    .iter()
                    .map(|u| u.as_str())
                    .collect::<Vec<_>>()
                    .join(", "),
                tool.key
            ));
        }
    }

    pub fn plan_install(&self, tool: &Tool, g: Gen) -> Res<Plan> {
        self.install_plan(tool, g, "install", &[])
    }

    pub fn plan_install_with(&self, tool: &Tool, g: Gen, args: &[&str]) -> Res<Plan> {
        self.install_plan(tool, g, "install", args)
    }

    fn install_plan(&self, tool: &Tool, g: Gen, action: &'static str, args: &[&str]) -> Res<Plan> {
        if !tool.has(g) {
            return refuse(format!("{} has no {g} version", tool.key));
        }
        let status = self.tool(tool);
        let (_, mut cmd) = self.installer(tool, g, args)?;
        let (mut steps, mut notes) = (Vec::new(), Vec::new());
        let was_installed = status.installed(g);
        if was_installed && action == "install" {
            notes.push(format!("{g} already installed: reinstalling"));
        }
        match g {
            Gen::V1 => {
                // v1 installers ignore v2: stop its daemon first
                // so there are never two.
                self.stop_running(tool, Gen::V2, "coexistence", &mut steps, &mut notes);
                steps.push(Step::Run { cmd });
            }
            Gen::V2 => {
                let port = tool.v2.as_ref().expect("has(V2)");
                let avail = status
                    .v2
                    .as_ref()
                    .and_then(|s| s.availability.clone())
                    .unwrap_or(Availability::Unavailable);
                match &avail {
                    Availability::Unavailable => {
                        return refuse(format!(
                            "{} v2: no release binary (GitHub: authenticated `gh` and a \
                             published release) and no cargo — install rustup, \
                             put a binary in {}/dist/bin/{}/{} or set {}",
                            tool.key, port.crate_dir, self.host.arch, port.bin, port.bin_env
                        ));
                    }
                    Availability::Cargo { .. } => notes.push(
                        "no release binary: the crate will be built (cargo build --release)"
                            .into(),
                    ),
                    Availability::Release { tag, .. } => notes.push(format!(
                        "binary from release {tag}: downloaded and verified (SHA-256) before installation"
                    )),
                    _ => {}
                }
                if let Some(p) = avail.bin_override() {
                    cmd.env
                        .push((port.bin_env.clone(), p.display().to_string()));
                }
                steps.push(Step::Run { cmd });
                if let Availability::Release {
                    version: Some(v), ..
                }
                | Availability::Verified {
                    version: Some(v), ..
                } = &avail
                {
                    steps.push(Step::SetVersion {
                        path: self.paths.app_dir(&tool.key).join("VERSION"),
                        version: v.clone(),
                    });
                }
                // `dist/install.sh` already disables v1; guaranteed here
                // too (idempotent) so as not to depend on each script.
                // `--settings-only` (widgets) installs no Rust service: the v1 daemon
                // stays in place, untouched.
                if !args.contains(&"--settings-only") {
                    self.stop_running(tool, Gen::V1, "coexistence", &mut steps, &mut notes);
                }
                // An already-started `.service` does not reread the replaced binary.
                if was_installed {
                    for u in port.services.iter().filter(|u| u.ends_with(".service")) {
                        let live =
                            self.paths.unit_dir().join(u).is_file() && self.init.is_active(u);
                        if live {
                            steps.push(Step::Unit {
                                op: UnitOp::Restart,
                                unit: u.clone(),
                                required: false,
                            });
                        }
                    }
                }
            }
        }
        Ok(Plan {
            tool: tool.key.clone(),
            action,
            gen: g,
            steps,
            notes,
        })
    }

    pub fn plan_update(
        &self,
        manifest: &Manifest,
        only: Option<&Tool>,
        force: bool,
    ) -> (Vec<Plan>, Vec<Skipped>, Vec<String>) {
        let (mut plans, mut skipped, mut errors) = (Vec::new(), Vec::new(), Vec::new());
        for tool in manifest
            .tools
            .iter()
            .filter(|t| only.is_none_or(|o| o.key == t.key))
        {
            let st = self.tool(tool);
            for g in Gen::ALL {
                let Some(s) = st.gen(g).filter(|s| s.installed) else {
                    continue;
                };
                if !(s.outdated || force) {
                    skipped.push(Skipped {
                        tool: tool.key.clone(),
                        gen: g,
                        reason: "up to date".into(),
                    });
                    continue;
                }
                match self.install_plan(tool, g, "update", &[]) {
                    Ok(p) => plans.push(p),
                    Err(e) => errors.push(format!("{} ({g}): {e}", tool.key)),
                }
            }
        }
        (plans, skipped, errors)
    }

    pub fn plan_remove(
        &self,
        manifest: &Manifest,
        tool: &Tool,
        gen: Option<Gen>,
        all: bool,
    ) -> Res<Vec<Plan>> {
        let st = self.tool(tool);
        let installed: Vec<Gen> = Gen::ALL.into_iter().filter(|g| st.installed(*g)).collect();
        let chosen: Vec<Gen> = match (gen, all, installed.as_slice()) {
            (_, _, []) => return refuse(format!("{} is not installed", tool.key)),
            (Some(g), _, inst) if inst.contains(&g) => vec![g],
            (Some(g), _, _) => {
                return refuse(format!("{}: version {g} is not installed", tool.key))
            }
            (None, true, inst) => inst.to_vec(),
            (None, false, [only]) => vec![*only],
            (None, false, _) => {
                return refuse(format!(
                    "{} is installed as v1 and v2: specify --v1, --v2 or --all",
                    tool.key
                ))
            }
        };
        chosen
            .into_iter()
            .map(|g| self.plan_remove_gen(manifest, tool, &st, g))
            .collect()
    }

    fn plan_remove_gen(
        &self,
        manifest: &Manifest,
        tool: &Tool,
        st: &ToolStatus,
        g: Gen,
    ) -> Res<Plan> {
        let mut notes = vec!["settings in ~/.config are kept".to_string()];
        let mut steps = Vec::new();
        // The crate uninstaller also removes what the data file does not
        // say (panel button, shortcuts, links in ~/.local/bin).
        let uninstaller = match g {
            Gen::V2 => self.installer(tool, g, &["uninstall"]).ok().map(|(_, c)| c),
            Gen::V1 => None,
        };
        if let Some(cmd) = uninstaller {
            steps.push(Step::Run { cmd });
        } else {
            if g == Gen::V2 {
                notes.push(
                    "sources not found: native removal (any panel button and shortcuts not removed)"
                        .into(),
                );
            }
            self.native_removal(manifest, tool, g, &mut steps);
        }
        let other = g.other();
        if st.installed(other)
            && tool.has(other)
            && !st.gen(other).is_some_and(|s| s.running)
            && !tool.services(other).is_empty()
        {
            notes.push(format!(
                "{other} is installed but stopped: `switch {} {other}` re-enables it",
                tool.key
            ));
        }
        Ok(Plan {
            tool: tool.key.clone(),
            action: "remove",
            gen: g,
            steps,
            notes,
        })
    }

    fn native_removal(&self, manifest: &Manifest, tool: &Tool, g: Gen, steps: &mut Vec<Step>) {
        let units = self.paths.unit_dir();
        for u in tool.services(g) {
            steps.push(Step::Unit {
                op: UnitOp::Disable,
                unit: u.clone(),
                required: false,
            });
            steps.push(Step::RemoveFile {
                path: units.join(u),
            });
        }
        if !tool.services(g).is_empty() {
            steps.push(Step::DaemonReload);
        }
        if let Some(path) = self.paths.tool_dir(tool, g) {
            steps.push(Step::RemoveDir { path });
        }
        if let Some(old) = self
            .paths
            .legacy_v2_dir(tool)
            .filter(|_| g == Gen::V2)
            .filter(|d| std::fs::symlink_metadata(d).is_ok())
        {
            steps.push(Step::RemoveDir { path: old });
        }
        if let Some(prefix) = tool.desktop_prefix(g) {
            let nested = nested_prefixes(manifest, prefix);
            let apps = self.paths.applications();
            let mut names: Vec<String> = std::fs::read_dir(&apps)
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|n| owns_desktop(n, prefix, &nested))
                .collect();
            names.sort();
            steps.extend(
                names
                    .into_iter()
                    .map(|n| Step::RemoveFile { path: apps.join(n) }),
            );
        }
    }

    pub fn plan_switch(&self, tool: &Tool, to: Gen) -> Res<Plan> {
        if !tool.has(to) {
            return refuse(format!("{} has no {to} version", tool.key));
        }
        let st = self.tool(tool);
        if !st.installed(to) {
            let mut p = self.install_plan(tool, to, "switch", &[])?;
            p.notes
                .insert(0, format!("{to} is not installed: installing"));
            return Ok(p);
        }
        let (mut steps, mut notes) = (Vec::new(), Vec::new());
        self.stop_running(tool, to.other(), "bascule", &mut steps, &mut notes);
        let svc = tool.services(to);
        if svc.is_empty() {
            notes.push(format!(
                "{} has no service: the v1 and v2 launchers coexist, nothing else to enable",
                tool.key
            ));
        }
        for u in primary_units(svc) {
            if !self.paths.unit_dir().join(u).is_file() {
                notes.push(format!(
                    "unit {u} missing from ~/.config/systemd/user: reinstall {to}"
                ));
            } else if !(self.init.is_enabled(u) && self.init.is_active(u)) {
                steps.push(Step::Unit {
                    op: UnitOp::Enable,
                    unit: u.clone(),
                    required: true,
                });
            }
        }
        if steps.is_empty() {
            notes.push(format!(
                "nothing to do: {to} is already the active generation"
            ));
        }
        Ok(Plan {
            tool: tool.key.clone(),
            action: "switch",
            gen: to,
            steps,
            notes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_ownership_excludes_nested_prefixes() {
        let nested = ["com.github.t.rs"];
        assert!(owns_desktop(
            "com.github.t.desktop",
            "com.github.t",
            &nested
        ));
        assert!(owns_desktop(
            "com.github.t.PanelButton.desktop",
            "com.github.t",
            &nested
        ));
        assert!(!owns_desktop(
            "com.github.t.rs.desktop",
            "com.github.t",
            &nested
        ));
        assert!(!owns_desktop(
            "com.github.t.rs.PanelButton.desktop",
            "com.github.t",
            &nested
        ));
        assert!(!owns_desktop(
            "com.github.tx.desktop",
            "com.github.t",
            &nested
        ));
        assert!(owns_desktop(
            "com.github.t.rs.desktop",
            "com.github.t.rs",
            &[]
        ));
    }

    #[test]
    fn timer_activates_instead_of_its_service() {
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(primary_units(&s(&["u.timer", "u.service"])), ["u.timer"]);
        assert_eq!(primary_units(&s(&["d.service"])), ["d.service"]);
    }
}
