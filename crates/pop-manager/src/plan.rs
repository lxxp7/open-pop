use crate::manifest::{Manifest, Tool};
use crate::runner::Cmd;
use crate::source::Availability;
use crate::state::Probe;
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
    pub reason: String,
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
        .map(|t| t.port.desktop_prefix.as_str())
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

    fn installer(&self, tool: &Tool, args: &[&str]) -> Res<(PathBuf, Cmd)> {
        let rel = tool.port.installer_rel();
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

    pub fn plan_install(&self, tool: &Tool) -> Res<Plan> {
        self.install_plan(tool, "install", &[])
    }

    pub fn plan_install_with(&self, tool: &Tool, args: &[&str]) -> Res<Plan> {
        self.install_plan(tool, "install", args)
    }

    fn install_plan(&self, tool: &Tool, action: &'static str, args: &[&str]) -> Res<Plan> {
        let status = self.tool(tool);
        let (_, mut cmd) = self.installer(tool, args)?;
        let (mut steps, mut notes) = (Vec::new(), Vec::new());
        let was_installed = status.installed();
        if was_installed && action == "install" {
            notes.push("already installed: reinstalling".to_string());
        }
        let port = &tool.port;
        let avail = status
            .state
            .availability
            .clone()
            .unwrap_or(Availability::Unavailable);
        match &avail {
            Availability::Unavailable => {
                return refuse(format!(
                    "{}: no release binary (GitHub: authenticated `gh` and a \
                     published release) and no cargo — install rustup, \
                     put a binary in {}/dist/bin/{}/{} or set {}",
                    tool.key, port.crate_dir, self.host.arch, port.bin, port.bin_env
                ));
            }
            Availability::Cargo { .. } => notes
                .push("no release binary: the crate will be built (cargo build --release)".into()),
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
        // An already-started `.service` does not reread the replaced binary.
        if was_installed {
            for u in port.services.iter().filter(|u| u.ends_with(".service")) {
                let live = self.paths.unit_dir().join(u).is_file() && self.init.is_active(u);
                if live {
                    steps.push(Step::Unit {
                        op: UnitOp::Restart,
                        unit: u.clone(),
                        required: false,
                    });
                }
            }
        }
        Ok(Plan {
            tool: tool.key.clone(),
            action,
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
            if !st.installed() {
                continue;
            }
            if !(st.state.outdated || force) {
                skipped.push(Skipped {
                    tool: tool.key.clone(),
                    reason: "up to date".into(),
                });
                continue;
            }
            match self.install_plan(tool, "update", &[]) {
                Ok(p) => plans.push(p),
                Err(e) => errors.push(format!("{}: {e}", tool.key)),
            }
        }
        (plans, skipped, errors)
    }

    pub fn plan_remove(&self, manifest: &Manifest, tool: &Tool) -> Res<Plan> {
        if !self.tool(tool).installed() {
            return refuse(format!("{} is not installed", tool.key));
        }
        let mut notes = vec!["settings in ~/.config are kept".to_string()];
        let mut steps = Vec::new();
        // The crate uninstaller also removes what the data file does not
        // say (panel button, shortcuts, links in ~/.local/bin).
        if let Ok((_, cmd)) = self.installer(tool, &["uninstall"]) {
            steps.push(Step::Run { cmd });
        } else {
            notes.push(
                "sources not found: native removal (any panel button and shortcuts not removed)"
                    .into(),
            );
            self.native_removal(manifest, tool, &mut steps);
        }
        Ok(Plan {
            tool: tool.key.clone(),
            action: "remove",
            steps,
            notes,
        })
    }

    fn native_removal(&self, manifest: &Manifest, tool: &Tool, steps: &mut Vec<Step>) {
        let units = self.paths.unit_dir();
        let port = &tool.port;
        for u in &port.services {
            steps.push(Step::Unit {
                op: UnitOp::Disable,
                unit: u.clone(),
                required: false,
            });
            steps.push(Step::RemoveFile {
                path: units.join(u),
            });
        }
        if !port.services.is_empty() {
            steps.push(Step::DaemonReload);
        }
        steps.push(Step::RemoveDir {
            path: self.paths.tool_dir(tool),
        });
        let old = self.paths.legacy_tool_dir(tool);
        if std::fs::symlink_metadata(&old).is_ok() {
            steps.push(Step::RemoveDir { path: old });
        }
        let prefix = &port.desktop_prefix;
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
}
