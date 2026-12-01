use crate::actions::RowAction;
use crate::cli::{self, Command, Ctx, Opts};
use crate::manifest::Manifest;
use crate::migrate;
use crate::paths::Paths;
use crate::release::ReleaseSource;
use crate::repo::Repo;
use crate::source::BinarySource;
use crate::state::ToolStatus;
use crate::sync;
use std::cell::RefCell;
use std::io::{self, Write};
use std::path::PathBuf;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Snapshot {
    pub repo: Option<PathBuf>,
    pub managed: bool,
    pub manifest: Option<Manifest>,
    pub tools: Vec<ToolStatus>,
    pub migratable: Vec<String>,
    pub tools_home: PathBuf,
    pub relocate: Vec<String>,
    pub warning: Option<String>,
    pub error: Option<String>,
}

pub fn scan(ctx: &Ctx, refresh: bool) -> Snapshot {
    let opts = Opts::default();
    let mut warning = None;
    let mut loaded = match cli::load(ctx, &opts) {
        Ok(l) => l,
        Err(e) => {
            return Snapshot {
                error: Some(e),
                ..Snapshot::default()
            }
        }
    };
    if refresh {
        if let Some(repo) = loaded
            .repo
            .as_ref()
            .filter(|r| sync::is_managed(r, &ctx.paths))
        {
            match sync::refresh(ctx.runner, repo, &mut |_| {}) {
                Ok(n) if n > 0 => match cli::load(ctx, &opts) {
                    Ok(l) => loaded = l,
                    Err(e) => {
                        return Snapshot {
                            error: Some(e),
                            ..Snapshot::default()
                        }
                    }
                },
                Ok(_) => {}
                Err(e) => warning = Some(e),
            }
        }
    }
    // Versions published in the latest release (metadata only), to
    // know what is outdated even if the repository moved on without a new binary.
    let lookup = if refresh {
        cli::lookup_release(ctx, &opts)
    } else {
        cli::Lookup {
            release: None,
            error: None,
        }
    };
    let meta = lookup.release.as_ref().map(ReleaseSource::metadata);
    let tools = cli::with_probe_release(
        ctx,
        &loaded,
        meta.as_ref().map(|s| s as &dyn BinarySource),
        |probe| probe.all(&loaded.manifest),
    );
    let migratable = migrate::pending(ctx, &loaded.manifest);
    let relocate = crate::relocate::detect(&ctx.paths, &loaded.manifest).describe();
    let managed = loaded
        .repo
        .as_ref()
        .is_some_and(|r| sync::is_managed(r, &ctx.paths));
    Snapshot {
        repo: loaded.repo.map(|r| r.root),
        managed,
        manifest: Some(loaded.manifest),
        tools,
        migratable,
        tools_home: ctx.paths.tools_home().to_path_buf(),
        relocate,
        warning,
        error: None,
    }
}

pub fn installed_binary(manifest: &Manifest, paths: &Paths, key: &str) -> Option<PathBuf> {
    let tool = manifest.tools.iter().find(|t| t.key == key)?;
    let port = tool.v2.as_ref()?;
    [
        paths.app_dir(&tool.key),
        paths.legacy_app_dir(&port.install_dir),
    ]
    .into_iter()
    .map(|d| d.join(&port.bin))
    .find(|p| p.is_file())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Job {
    Tool { tool: String, action: RowAction },
    UpdateAll,
    CloneRepo,
    Migrate { preview: bool },
    Relocate { preview: bool },
}

/// `Write` -> log adapter: the command-line output reaches the
/// window as it is produced. `cli::run` takes a normal output and an
/// error output; both feed the same log.
struct Log<'a, 'b>(&'a RefCell<&'b mut dyn FnMut(&str)>);

impl Write for Log<'_, '_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        (self.0.borrow_mut())(&String::from_utf8_lossy(buf));
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn run_cli(ctx: &Ctx, opts: &Opts, cmd: &Command, log: &mut dyn FnMut(&str)) -> bool {
    let log = RefCell::new(log);
    cli::run(ctx, opts, cmd, &mut Log(&log), &mut Log(&log)) == 0
}

/// Brings the repository up to date before installing or updating, if it is managed by
/// the manager. A failure (offline) stops nothing: the local copy is used.
fn sync_sources(ctx: &Ctx, log: &mut dyn FnMut(&str)) {
    let Ok(Some(repo)) = Repo::locate(
        None,
        ctx.env_repo.as_deref(),
        ctx.exe.as_deref(),
        &ctx.paths,
    ) else {
        return;
    };
    if !sync::is_managed(&repo, &ctx.paths) {
        return;
    }
    log("Updating the repository…\n");
    if let Err(e) = sync::pull(ctx.runner, &repo, log) {
        log(&format!(
            "!! Repository not synchronized ({e}): the local copy is used.\n"
        ));
    }
}

pub fn run_with(ctx: &Ctx, job: &Job, log: &mut dyn FnMut(&str)) -> bool {
    match job {
        Job::CloneRepo => match sync::clone_repo(ctx.runner, &ctx.paths, log) {
            Ok(()) => true,
            Err(e) => {
                log(&format!("!! {e}\n"));
                false
            }
        },
        Job::UpdateAll => {
            sync_sources(ctx, log);
            run_cli(ctx, &Opts::default(), &Command::Update(None), log)
        }
        Job::Migrate { preview } => {
            if !preview {
                sync_sources(ctx, log);
            }
            let opts = Opts {
                yes: true,
                dry_run: *preview,
                ..Opts::default()
            };
            run_cli(ctx, &opts, &Command::Migrate, log)
        }
        Job::Relocate { preview } => {
            let opts = Opts {
                yes: true,
                dry_run: *preview,
                ..Opts::default()
            };
            run_cli(ctx, &opts, &Command::Relocate, log)
        }
        Job::Tool { tool, action } => {
            if action.needs_sources() {
                sync_sources(ctx, log);
            }
            let (opts, cmd) = action.command(tool);
            run_cli(ctx, &opts, &cmd, log)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manifest::Gen;
    use crate::paths::Paths;
    use crate::runner::{Cmd, Runner};
    use crate::source::Host;
    use crate::testing::{NoProcs, RecordingInit, RecordingRunner};
    use std::collections::HashMap;
    use std::ffi::OsString;
    use std::fs;

    const M: &str = r#"{"schema_version":2,"tools":[
      {"key":"a","name":"A","description":"d","dir":"a","install_dir":"ia","desktop_prefix":"p.a","services":[],
       "rust":{"key":"a-rs","crate":"crates/a","bin":"a-bin","bin_env":"A_BIN","install_dir":"ia-rs",
               "desktop_prefix":"p.a.rs","services":[],"conflicts":{"services":[]}}}
    ]}"#;

    struct Bench {
        _tmp: tempfile::TempDir,
        paths: Paths,
        repo: PathBuf,
    }

    fn bench(managed: bool) -> Bench {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::new(tmp.path().join("home"));
        let repo = if managed {
            paths.repo()
        } else {
            tmp.path().join("checkout")
        };
        fs::create_dir_all(repo.join("apps/a")).unwrap();
        fs::create_dir_all(repo.join("crates/a/dist")).unwrap();
        fs::write(repo.join("manifest.json"), M).unwrap();
        fs::write(repo.join("apps/a/install.sh"), "").unwrap();
        fs::write(repo.join("crates/a/dist/install.sh"), "").unwrap();
        fs::write(
            repo.join("crates/a/Cargo.toml"),
            "[package]\nname=\"a\"\nversion = \"1.0.0\"\n",
        )
        .unwrap();
        if managed {
            fs::create_dir_all(repo.join(".git")).unwrap();
        }
        Bench {
            _tmp: tmp,
            paths,
            repo,
        }
    }

    fn ctx<'a>(b: &Bench, init: &'a RecordingInit, runner: &'a dyn Runner) -> Ctx<'a> {
        Ctx {
            paths: b.paths.clone(),
            host: Host {
                arch: "x86_64".into(),
                path: OsString::new(),
                overrides: HashMap::new(),
            },
            init,
            runner,
            source: None,
            procs: &NoProcs,
            releases: false,
            env_repo: Some(b.repo.clone()),
            exe: None,
        }
    }

    #[test]
    fn scan_reports_the_catalog_and_the_repo() {
        let b = bench(false);
        let init = RecordingInit::new();
        let runner = RecordingRunner::default();
        let snap = scan(&ctx(&b, &init, &runner), true);
        assert_eq!(snap.error, None);
        assert_eq!(snap.repo.as_deref(), Some(b.repo.as_path()));
        assert!(!snap.managed, "a development repository is not managed");
        assert_eq!(snap.tools.len(), 1);
        assert_eq!(snap.tools[0].key, "a");
        assert!(runner.ran.borrow().is_empty(), "no command: no network");
        assert!(init.calls().is_empty());
    }

    #[test]
    fn scan_with_a_bad_repo_is_an_error_state() {
        let b = bench(false);
        let init = RecordingInit::new();
        let runner = RecordingRunner::default();
        let mut c = ctx(&b, &init, &runner);
        c.env_repo = Some(b.repo.join("absent"));
        let snap = scan(&c, false);
        assert!(snap.error.as_deref().is_some_and(|e| e.contains("absent")));
        assert!(snap.tools.is_empty());
    }

    #[test]
    fn scan_without_a_repo_falls_back_to_the_embedded_catalog() {
        let b = bench(false);
        let init = RecordingInit::new();
        let runner = RecordingRunner::default();
        let mut c = ctx(&b, &init, &runner);
        c.env_repo = None;
        let snap = scan(&c, false);
        assert_eq!((snap.repo, snap.error), (None, None));
        assert!(snap.tools.len() >= 8, "built-in catalogue");
    }

    #[test]
    fn refresh_fetches_only_the_managed_clone_and_a_failure_is_a_warning() {
        let b = bench(true);
        let init = RecordingInit::new();
        let runner = RecordingRunner {
            exit_code: 1,
            output: vec!["fatal: unable to access".into()],
            ..RecordingRunner::default()
        };
        let mut c = ctx(&b, &init, &runner);
        c.env_repo = None;
        let snap = scan(&c, true);
        assert!(snap.managed);
        assert_eq!(snap.warning.as_deref(), Some("fatal: unable to access"));
        assert_eq!(snap.tools.len(), 1, "the local state is still read");
        let ran = runner.ran.borrow();
        assert_eq!(ran.len(), 1);
        assert!(ran[0].argv.join(" ").starts_with("git fetch"));
        drop(ran);
        let n = runner.ran.borrow().len();
        scan(&c, false);
        assert_eq!(runner.ran.borrow().len(), n);
    }

    #[test]
    fn a_tool_job_runs_the_cli_command_and_streams_its_output() {
        let b = bench(false);
        let init = RecordingInit::new();
        let runner = RecordingRunner {
            output: vec!["installation in progress".into()],
            ..RecordingRunner::default()
        };
        let c = ctx(&b, &init, &runner);
        let mut log = String::new();
        let ok = run_with(
            &c,
            &Job::Tool {
                tool: "a".into(),
                action: RowAction::Install(Gen::V1),
            },
            &mut |l| log.push_str(l),
        );
        assert!(ok, "{log}");
        assert!(log.contains("==> a (v1): install"), "{log}");
        assert!(log.contains("installation in progress"), "{log}");
        assert!(log.contains("done ✓"), "{log}");
        assert!(
            runner.ran.borrow()[0].argv[1].ends_with("apps/a/install.sh"),
            "{:?}",
            runner.ran.borrow()[0]
        );
    }

    #[test]
    fn a_refused_job_reports_why_and_fails() {
        let b = bench(false);
        let init = RecordingInit::new();
        let runner = RecordingRunner::default();
        let c = ctx(&b, &init, &runner);
        let mut log = String::new();
        let ok = run_with(
            &c,
            &Job::Tool {
                tool: "a".into(),
                action: RowAction::Install(Gen::V2),
            },
            &mut |l| log.push_str(l),
        );
        assert!(!ok);
        assert!(log.contains("no release binary"), "{log}");
        assert!(runner.ran.borrow().is_empty(), "nothing is run");
    }

    #[test]
    fn a_failing_installer_fails_the_job() {
        let b = bench(false);
        let init = RecordingInit::new();
        let runner = RecordingRunner {
            exit_code: 3,
            ..RecordingRunner::default()
        };
        let c = ctx(&b, &init, &runner);
        let mut log = String::new();
        let job = Job::Tool {
            tool: "a".into(),
            action: RowAction::Install(Gen::V1),
        };
        assert!(!run_with(&c, &job, &mut |l| log.push_str(l)));
        assert!(log.contains("code 3"), "{log}");
    }

    #[test]
    fn installing_pulls_the_managed_clone_first_and_offline_does_not_stop_it() {
        let b = bench(true);
        let init = RecordingInit::new();
        let runner = RecordingRunner {
            exit_code: 1,
            ..RecordingRunner::default()
        };
        let mut c = ctx(&b, &init, &runner);
        c.env_repo = None;
        let mut log = String::new();
        let job = Job::Tool {
            tool: "a".into(),
            action: RowAction::Install(Gen::V1),
        };
        run_with(&c, &job, &mut |l| log.push_str(l));
        let ran: Vec<String> = runner
            .ran
            .borrow()
            .iter()
            .map(|c| c.argv.join(" "))
            .collect();
        assert!(ran[0].starts_with("git pull"), "{ran:?}");
        assert!(
            ran.iter().any(|c| c.ends_with("apps/a/install.sh")),
            "{ran:?}"
        );
        assert!(log.contains("Repository not synchronized"), "{log}");
    }

    #[test]
    fn a_removal_does_not_touch_the_network() {
        let b = bench(true);
        let init = RecordingInit::new();
        fs::create_dir_all(b.paths.share().join("ia")).unwrap();
        let runner = RecordingRunner::default();
        let mut c = ctx(&b, &init, &runner);
        c.env_repo = None;
        let mut log = String::new();
        let job = Job::Tool {
            tool: "a".into(),
            action: RowAction::Remove(Gen::V1),
        };
        assert!(run_with(&c, &job, &mut |l| log.push_str(l)), "{log}");
        assert!(!b.paths.share().join("ia").exists());
        assert!(!runner.ran.borrow().iter().any(|c: &Cmd| c.argv[0] == "git"));
    }

    #[test]
    fn the_installed_binary_is_found_only_once_installed() {
        let b = bench(false);
        let m = Manifest::parse(M).unwrap();
        assert_eq!(installed_binary(&m, &b.paths, "a"), None);
        let dir = b.paths.share().join("ia-rs");
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("a-bin"), "").unwrap();
        assert_eq!(installed_binary(&m, &b.paths, "a"), Some(dir.join("a-bin")));
        assert_eq!(installed_binary(&m, &b.paths, "unknown"), None);
    }

    #[test]
    fn update_all_with_nothing_installed_says_so() {
        let b = bench(false);
        let init = RecordingInit::new();
        let runner = RecordingRunner::default();
        let c = ctx(&b, &init, &runner);
        let mut log = String::new();
        assert!(run_with(&c, &Job::UpdateAll, &mut |l| log.push_str(l)));
        assert!(log.contains("Nothing to do"), "{log}");
    }

    #[test]
    fn cloning_fails_cleanly_without_gh() {
        let b = bench(false);
        let init = RecordingInit::new();
        let runner = RecordingRunner {
            exit_code: 1,
            ..RecordingRunner::default()
        };
        let c = ctx(&b, &init, &runner);
        let mut log = String::new();
        assert!(!run_with(&c, &Job::CloneRepo, &mut |l| log.push_str(l)));
        assert!(log.contains("gh auth login"), "{log}");
    }
}
