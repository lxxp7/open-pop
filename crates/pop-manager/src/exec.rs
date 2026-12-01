use crate::init::Init;
use crate::paths::Paths;
use crate::plan::{Plan, Skipped, Step, UnitOp};
use crate::runner::Runner;
use serde::Serialize;
use std::fs;
use std::path::Path;

const KEEP_LINES: usize = 200;

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct StepResult {
    pub ok: bool,
    pub message: Option<String>,
    pub output: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct PlanReport {
    #[serde(flatten)]
    pub plan: Plan,
    pub executed: bool,
    pub ok: bool,
    pub results: Vec<StepResult>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Outcome {
    pub dry_run: bool,
    pub ok: bool,
    pub plans: Vec<PlanReport>,
    pub skipped: Vec<Skipped>,
    pub errors: Vec<String>,
}

pub struct Executor<'a> {
    pub paths: &'a Paths,
    pub init: &'a dyn Init,
    pub runner: &'a dyn Runner,
}

/// Is `p` strictly under `base`? Safety guard for deletions.
fn strictly_under(p: &Path, base: &Path) -> bool {
    p != base && p.starts_with(base) && !p.components().any(|c| c.as_os_str() == "..")
}

impl Executor<'_> {
    fn in_install_area(&self, p: &Path) -> bool {
        strictly_under(p, &self.paths.share()) || strictly_under(p, &self.paths.apps())
    }

    /// Runs the steps in order; stops at the first failing
    /// mandatory step. `on_line` receives the installers' output.
    pub fn execute(&self, plan: &Plan, on_line: &mut dyn FnMut(&str)) -> PlanReport {
        let mut results = Vec::new();
        let mut ok = true;
        for step in &plan.steps {
            let (res, required) = self.step(step, on_line);
            let failed_required = !res.ok && required;
            results.push(res);
            if failed_required {
                ok = false;
                break;
            }
        }
        PlanReport {
            plan: plan.clone(),
            executed: true,
            ok,
            results,
        }
    }

    pub fn dry(plan: &Plan) -> PlanReport {
        PlanReport {
            plan: plan.clone(),
            executed: false,
            ok: true,
            results: Vec::new(),
        }
    }

    fn step(&self, step: &Step, on_line: &mut dyn FnMut(&str)) -> (StepResult, bool) {
        let done = |r: Result<(), String>, required: bool| {
            let (ok, message) = match r {
                Ok(()) => (true, None),
                Err(e) => (false, Some(e)),
            };
            (
                StepResult {
                    ok,
                    message,
                    output: Vec::new(),
                },
                required,
            )
        };
        match step {
            Step::Run { cmd } => {
                let mut tail: std::collections::VecDeque<String> = Default::default();
                let code = self.runner.run(cmd, &mut |l| {
                    on_line(l);
                    if tail.len() == KEEP_LINES {
                        tail.pop_front();
                    }
                    tail.push_back(l.to_string());
                });
                let (ok, message) = match code {
                    Ok(0) => (true, None),
                    Ok(c) => (false, Some(format!("the installer failed (code {c})"))),
                    Err(e) => (false, Some(format!("cannot launch: {e}"))),
                };
                (
                    StepResult {
                        ok,
                        message,
                        output: tail.into(),
                    },
                    true,
                )
            }
            Step::Unit { op, unit, required } => {
                let r = match op {
                    UnitOp::Disable => self.init.disable_now(unit),
                    UnitOp::Enable => self.init.enable_now(unit),
                    UnitOp::Restart => self.init.restart(unit),
                };
                done(r, *required)
            }
            Step::DaemonReload => done(self.init.daemon_reload(), false),
            Step::Terminate { pid, .. } => {
                let cmd = crate::runner::Cmd {
                    argv: vec!["kill".into(), "-TERM".into(), pid.to_string()],
                    cwd: None,
                    env: Vec::new(),
                };
                let r = match self.runner.run(&cmd, &mut |_| {}) {
                    Ok(0) => Ok(()),
                    Ok(_) => Ok(()),
                    Err(e) => Err(format!("kill: {e}")),
                };
                done(r, false)
            }
            Step::PanelRemove { file, applet } => {
                let r = common::panel::remove(file, applet)
                    .map(|_| ())
                    .map_err(|e| e.to_string());
                done(r, true)
            }
            Step::SetVersion { path, version } => {
                let r = if !self.in_install_area(path) {
                    Err(format!(
                        "refusing to write {} (outside the install directories)",
                        path.display()
                    ))
                } else {
                    fs::write(path, format!("{version}\n")).map_err(|e| e.to_string())
                };
                done(r, false)
            }
            Step::RemoveDir { path } => {
                let r = if !self.in_install_area(path) {
                    Err(format!(
                        "refusing to delete {} (outside the install directories)",
                        path.display()
                    ))
                } else {
                    match fs::symlink_metadata(path) {
                        Err(_) => Ok(()),
                        Ok(m) if m.file_type().is_symlink() => {
                            fs::remove_file(path).map_err(|e| e.to_string())
                        }
                        Ok(_) => fs::remove_dir_all(path).map_err(|e| e.to_string()),
                    }
                };
                done(r, true)
            }
            Step::RemoveFile { path } => {
                let ok_place =
                    self.in_install_area(path) || strictly_under(path, &self.paths.unit_dir());
                let r = if !ok_place {
                    Err(format!(
                        "refusing to delete {} (outside the user's directories)",
                        path.display()
                    ))
                } else {
                    match fs::remove_file(path) {
                        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
                        _ => Ok(()),
                    }
                };
                done(r, true)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::Gen;
    use crate::testing::{RecordingInit, RecordingRunner};

    fn plan(steps: Vec<Step>) -> Plan {
        Plan {
            tool: "t".into(),
            action: "install",
            gen: Gen::V2,
            steps,
            notes: vec![],
        }
    }

    #[test]
    fn stops_at_first_failing_required_step() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::new(tmp.path());
        let init = RecordingInit::new().with_failing("b.service");
        let runner = RecordingRunner::default();
        let ex = Executor {
            paths: &paths,
            init: &init,
            runner: &runner,
        };
        let unit = |op, u: &str, required| Step::Unit {
            op,
            unit: u.into(),
            required,
        };
        let p = plan(vec![
            unit(UnitOp::Disable, "b.service", false),
            unit(UnitOp::Enable, "b.service", true),
            unit(UnitOp::Enable, "c.service", true),
        ]);
        let r = ex.execute(&p, &mut |_| {});
        assert!(!r.ok);
        assert_eq!(r.results.len(), 2);
        assert!(!r.results[0].ok && r.results[0].message.is_some());
        assert_eq!(
            init.calls(),
            ["disable-now b.service", "enable-now b.service"]
        );
    }

    #[test]
    fn deletions_are_confined_to_user_directories() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::new(tmp.path().join("home"));
        fs::create_dir_all(paths.share().join("x-rs")).unwrap();
        fs::write(paths.share().join("x-rs/bin"), "").unwrap();
        let outside = tmp.path().join("outside");
        fs::create_dir_all(&outside).unwrap();
        let ex = Executor {
            paths: &paths,
            init: &RecordingInit::new(),
            runner: &RecordingRunner::default(),
        };
        let r = ex.execute(
            &plan(vec![
                Step::RemoveDir {
                    path: paths.share(),
                },
                Step::RemoveDir {
                    path: paths.share().join("../../outside"),
                },
                Step::RemoveDir {
                    path: outside.clone(),
                },
                Step::RemoveFile {
                    path: outside.join("f"),
                },
            ]),
            &mut |_| {},
        );
        assert!(!r.ok);
        assert!(r.results[0].message.as_ref().unwrap().contains("refus"));
        assert!(outside.is_dir() && paths.share().join("x-rs/bin").exists());
        let r = ex.execute(
            &plan(vec![
                Step::RemoveDir {
                    path: paths.share().join("x-rs"),
                },
                Step::RemoveDir {
                    path: paths.share().join("x-rs"),
                },
            ]),
            &mut |_| {},
        );
        assert!(r.ok);
        assert!(!paths.share().join("x-rs").exists());
    }

    #[test]
    fn symlinked_install_dir_is_unlinked_not_followed() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::new(tmp.path().join("home"));
        fs::create_dir_all(paths.share()).unwrap();
        let target = tmp.path().join("precious");
        fs::create_dir_all(&target).unwrap();
        fs::write(target.join("data"), "x").unwrap();
        std::os::unix::fs::symlink(&target, paths.share().join("link")).unwrap();
        let ex = Executor {
            paths: &paths,
            init: &RecordingInit::new(),
            runner: &RecordingRunner::default(),
        };
        let r = ex.execute(
            &plan(vec![Step::RemoveDir {
                path: paths.share().join("link"),
            }]),
            &mut |_| {},
        );
        assert!(r.ok);
        assert!(target.join("data").exists());
        assert!(!paths.share().join("link").exists());
    }

    #[test]
    fn run_step_reports_failure_and_keeps_output() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::new(tmp.path());
        let runner = RecordingRunner {
            exit_code: 3,
            output: vec!["a".into(), "b".into()],
            ..Default::default()
        };
        let ex = Executor {
            paths: &paths,
            init: &RecordingInit::new(),
            runner: &runner,
        };
        let cmd = crate::runner::Cmd {
            argv: vec!["x".into()],
            cwd: None,
            env: vec![],
        };
        let mut seen = Vec::new();
        let r = ex.execute(&plan(vec![Step::Run { cmd }]), &mut |l| {
            seen.push(l.to_string())
        });
        assert!(!r.ok);
        assert_eq!(seen, ["a", "b"]);
        assert_eq!(r.results[0].output, ["a", "b"]);
        assert!(r.results[0].message.as_ref().unwrap().contains("code 3"));
    }

    #[test]
    fn dry_report_is_not_executed() {
        let r = Executor::dry(&plan(vec![Step::DaemonReload]));
        assert!(!r.executed && r.ok && r.results.is_empty());
    }
}
