use crate::manifest::{Gen, Tool};
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Paths {
    home: PathBuf,
    config_home: PathBuf,
    tools_home: PathBuf,
}

impl Paths {
    pub fn new(home: impl Into<PathBuf>) -> Paths {
        let home = home.into();
        let config_home = home.join(".config");
        let tools_home = common::layout::resolve(&home, None);
        Paths {
            home,
            config_home,
            tools_home,
        }
    }

    pub fn with_tools_home(mut self, base: impl Into<PathBuf>) -> Paths {
        self.tools_home = base.into();
        self
    }

    /// `$HOME`, required to be absolute and different from `/`: this directory is the root of
    /// deletions, so we refuse to guess.
    pub fn from_env() -> Result<Paths, String> {
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .ok_or_else(|| "$HOME is not set".to_string())?;
        if !home.is_absolute() || home == Path::new("/") {
            return Err(format!("$HOME unusable: {}", home.display()));
        }
        let tools_home =
            common::layout::resolve(&home, std::env::var_os(common::layout::ENV).as_deref());
        let mut paths = Paths::new(home).with_tools_home(tools_home);
        // Rust tools write their settings under $XDG_CONFIG_HOME (absolute).
        if let Some(c) = std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .filter(|c| c.is_absolute())
        {
            paths.config_home = c;
        }
        Ok(paths)
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    pub fn share(&self) -> PathBuf {
        self.home.join(".local/share")
    }

    pub fn cache(&self) -> PathBuf {
        self.home.join(".cache/pop-manager")
    }

    pub fn tools_home(&self) -> &Path {
        &self.tools_home
    }

    pub fn apps(&self) -> PathBuf {
        self.tools_home.join("apps")
    }

    pub fn app_dir(&self, key: &str) -> PathBuf {
        common::layout::apps_dir_in(&self.tools_home, key)
    }

    pub fn backups(&self) -> PathBuf {
        self.tools_home.join("backups")
    }

    pub fn repo(&self) -> PathBuf {
        self.tools_home.join("repo")
    }

    pub fn bin_dir(&self) -> PathBuf {
        self.home.join(".local/bin")
    }

    pub fn legacy_app_dir(&self, install_dir: &str) -> PathBuf {
        self.share().join(install_dir)
    }

    pub fn tool_dir(&self, tool: &Tool, g: Gen) -> Option<PathBuf> {
        match g {
            Gen::V1 => tool.v1.as_ref().map(|l| self.share().join(&l.install_dir)),
            Gen::V2 => tool.v2.as_ref().map(|_| self.app_dir(&tool.key)),
        }
    }

    pub fn legacy_v2_dir(&self, tool: &Tool) -> Option<PathBuf> {
        tool.v2
            .as_ref()
            .map(|p| self.legacy_app_dir(&p.install_dir))
    }

    pub fn legacy_repo(&self) -> PathBuf {
        self.share().join("pop-manager/repo")
    }

    pub fn legacy_backups(&self) -> PathBuf {
        self.share().join("pop-manager/backups")
    }

    pub fn applications(&self) -> PathBuf {
        self.share().join("applications")
    }

    pub fn config(&self) -> PathBuf {
        self.config_home.clone()
    }

    pub fn shortcuts_file(&self) -> PathBuf {
        self.config_home
            .join("cosmic/com.system76.CosmicSettings.Shortcuts/v1/custom")
    }

    pub fn panel_file(&self) -> PathBuf {
        self.config_home
            .join("cosmic/com.system76.CosmicPanel.Panel/v1/plugins_wings")
    }

    pub fn unit_dir(&self) -> PathBuf {
        self.home.join(".config/systemd/user")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derived_paths() {
        let p = Paths::new("/h");
        assert_eq!(p.share(), Path::new("/h/.local/share"));
        assert_eq!(p.applications(), Path::new("/h/.local/share/applications"));
        assert_eq!(p.unit_dir(), Path::new("/h/.config/systemd/user"));
        assert_eq!(p.repo(), Path::new("/h/pop-tools/repo"));
        assert_eq!(p.backups(), Path::new("/h/pop-tools/backups"));
        assert_eq!(
            p.app_dir("organizer"),
            Path::new("/h/pop-tools/apps/organizer")
        );
        assert_eq!(
            p.legacy_repo(),
            Path::new("/h/.local/share/pop-manager/repo")
        );
    }

    #[test]
    fn tools_home_can_be_moved() {
        let p = Paths::new("/h").with_tools_home("/mnt/my tools");
        assert_eq!(p.repo(), Path::new("/mnt/my tools/repo"));
        assert_eq!(p.apps(), Path::new("/mnt/my tools/apps"));
    }
}
