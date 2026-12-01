//! Built on the thread that uses it (the managers are not `Send`).

use crate::cli::Ctx;
use crate::footprint::ProcFs;
use crate::init::SystemdUser;
use crate::paths::Paths;
use crate::runner::ProcessRunner;
use crate::source::Host;
use std::path::PathBuf;

pub struct System {
    paths: Paths,
    host: Host,
    init: SystemdUser,
    runner: ProcessRunner,
    env_repo: Option<PathBuf>,
    exe: Option<PathBuf>,
}

impl System {
    pub fn from_env() -> Result<System, String> {
        Ok(System {
            paths: Paths::from_env()?,
            host: Host::from_env(),
            init: SystemdUser,
            runner: ProcessRunner::default(),
            env_repo: std::env::var_os("POP_MANAGER_REPO").map(Into::into),
            exe: std::env::current_exe().ok(),
        })
    }

    pub fn without_env(mut self, vars: &[&str]) -> System {
        self.runner = ProcessRunner::default().without(vars);
        self
    }

    pub fn ctx(&self) -> Ctx<'_> {
        Ctx {
            paths: self.paths.clone(),
            host: self.host.clone(),
            init: &self.init,
            runner: &self.runner,
            source: None,
            procs: &ProcFs,
            releases: true,
            env_repo: self.env_repo.clone(),
            exe: self.exe.clone(),
        }
    }
}
