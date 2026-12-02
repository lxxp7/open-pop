//! Read-only: only `systemctl is-*` queries are made,
//! and only for units whose file exists.

use crate::init::Init;
use crate::manifest::{Manifest, Tool};
use crate::paths::Paths;
use crate::repo::Repo;
use crate::source::{Availability, BinarySource, Host};
use serde::Serialize;
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct UnitState {
    pub name: String,
    pub enabled: bool,
    pub active: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct InstallState {
    pub installed: bool,
    pub path: PathBuf,
    pub legacy_layout: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub available_version: Option<String>,
    pub outdated: bool,
    pub units: Vec<UnitState>,
    pub running: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub availability: Option<Availability>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ToolStatus {
    pub key: String,
    pub name: String,
    pub description: String,
    pub category: String,
    pub port_key: String,
    pub state: InstallState,
}

impl ToolStatus {
    pub fn installed(&self) -> bool {
        self.state.installed
    }
}

pub struct Probe<'a> {
    pub paths: &'a Paths,
    pub repo: Option<&'a Repo>,
    pub init: &'a dyn Init,
    pub host: &'a Host,
    pub source: &'a dyn BinarySource,
}

fn is_dir(p: &Path) -> bool {
    fs::metadata(p).is_ok_and(|m| m.is_dir())
}

pub(crate) fn is_real_dir(p: &Path) -> bool {
    fs::symlink_metadata(p).is_ok_and(|m| m.is_dir())
}

impl Probe<'_> {
    fn units(&self, names: &[String]) -> Vec<UnitState> {
        names
            .iter()
            .filter(|n| self.paths.unit_dir().join(n).is_file())
            .map(|n| UnitState {
                name: n.clone(),
                enabled: self.init.is_enabled(n),
                active: self.init.is_active(n),
            })
            .collect()
    }

    pub fn tool(&self, tool: &Tool) -> ToolStatus {
        let p = &tool.port;
        let mut dst = self.paths.tool_dir(tool);
        let mut legacy_layout = false;
        if !is_dir(&dst) {
            let old = self.paths.legacy_tool_dir(tool);
            if is_real_dir(&old) {
                dst = old;
                legacy_layout = true;
            }
        }
        let installed = is_dir(&dst);
        let units = if installed {
            self.units(&p.services)
        } else {
            Vec::new()
        };
        let running = units.iter().any(|u| u.enabled || u.active);
        let version = if installed {
            fs::read_to_string(dst.join("VERSION"))
                .ok()
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty())
        } else {
            None
        };
        // The published release is authoritative when known: the repository may
        // have moved on without a matching binary existing.
        let available_version = self
            .source
            .release(p)
            .and_then(|r| r.version)
            .or_else(|| self.repo.and_then(|r| r.crate_version(p)));
        let outdated = installed
            && match (&available_version, &version) {
                (None, _) => false,
                (Some(_), None) => true,
                (Some(a), Some(i)) => a != i,
            };
        ToolStatus {
            key: tool.key.clone(),
            name: tool.name.clone(),
            description: tool.description.clone(),
            category: tool.category.clone(),
            port_key: p.key.clone(),
            state: InstallState {
                installed,
                path: dst,
                legacy_layout,
                version,
                available_version,
                outdated,
                units,
                running,
                availability: Some(Availability::detect(self.source, p, self.host)),
            },
        }
    }

    pub fn all(&self, manifest: &Manifest) -> Vec<ToolStatus> {
        manifest.tools.iter().map(|t| self.tool(t)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::source::NoBinaries;
    use crate::testing::RecordingInit;
    use std::collections::HashMap;
    use std::ffi::OsString;

    const M: &str = r#"{"tools":[
      {"key":"a","name":"A",
       "rust":{"key":"a-rs","crate":"crates/a","bin":"a-bin","bin_env":"A_BIN","install_dir":"ia-rs",
               "desktop_prefix":"p.a.rs","services":["a-rs.service"]}}
    ]}"#;

    struct Fx {
        _tmp: tempfile::TempDir,
        paths: Paths,
        repo: Repo,
        host: Host,
        manifest: Manifest,
    }

    fn fx() -> Fx {
        let tmp = tempfile::tempdir().unwrap();
        let repo_root = tmp.path().join("repo");
        fs::create_dir_all(repo_root.join("crates/a")).unwrap();
        fs::write(repo_root.join("manifest.json"), M).unwrap();
        fs::write(
            repo_root.join("crates/a/Cargo.toml"),
            "[package]\nname=\"a\"\nversion = \"2.0.0\"\n",
        )
        .unwrap();
        let paths = Paths::new(tmp.path().join("home"));
        fs::create_dir_all(paths.share()).unwrap();
        fs::create_dir_all(paths.unit_dir()).unwrap();
        Fx {
            paths,
            repo: Repo::at(repo_root).unwrap(),
            host: Host {
                arch: "x86_64".into(),
                path: OsString::new(),
                overrides: HashMap::new(),
            },
            manifest: Manifest::parse(M).unwrap(),
            _tmp: tmp,
        }
    }

    fn probe<'a>(f: &'a Fx, init: &'a RecordingInit) -> Probe<'a> {
        Probe {
            paths: &f.paths,
            repo: Some(&f.repo),
            init,
            host: &f.host,
            source: &NoBinaries,
        }
    }

    #[test]
    fn nothing_installed() {
        let f = fx();
        let init = RecordingInit::new();
        let st = probe(&f, &init).tool(&f.manifest.tools[0]);
        assert!(!st.installed());
        assert_eq!(st.state.available_version.as_deref(), Some("2.0.0"));
        assert_eq!(st.port_key, "a-rs");
        assert!(init.calls().is_empty());
    }

    #[test]
    fn version_marker_drives_outdated() {
        let f = fx();
        let init = RecordingInit::new();
        let dir = f.paths.app_dir("a");
        fs::create_dir_all(&dir).unwrap();
        let t = &f.manifest.tools[0];
        assert!(probe(&f, &init).tool(t).state.outdated);
        fs::write(dir.join("VERSION"), "1.0.0\n").unwrap();
        let s = probe(&f, &init).tool(t).state;
        assert_eq!((s.version.as_deref(), s.outdated), (Some("1.0.0"), true));
        fs::write(dir.join("VERSION"), "2.0.0\n").unwrap();
        assert!(!probe(&f, &init).tool(t).state.outdated);
        let p = Probe {
            repo: None,
            ..probe(&f, &init)
        };
        assert!(!p.tool(t).state.outdated);
    }

    #[test]
    fn running_follows_enabled_or_active_units() {
        let f = fx();
        let t = &f.manifest.tools[0];
        fs::create_dir_all(f.paths.app_dir("a")).unwrap();
        fs::write(f.paths.unit_dir().join("a-rs.service"), "").unwrap();
        assert!(!probe(&f, &RecordingInit::new()).tool(t).state.running);
        let running = probe(&f, &RecordingInit::new().with_running("a-rs.service")).tool(t);
        assert!(running.state.running);
    }

    #[test]
    fn units_are_only_queried_when_their_file_exists() {
        let f = fx();
        let init = RecordingInit::new().with_running("a-rs.service");
        fs::create_dir_all(f.paths.app_dir("a")).unwrap();
        let s = probe(&f, &init).tool(&f.manifest.tools[0]).state;
        assert!(s.units.is_empty() && !s.running);
    }

    #[test]
    fn the_old_folder_layout_is_still_recognised() {
        let f = fx();
        fs::create_dir_all(f.paths.share().join("ia-rs")).unwrap();
        let s = probe(&f, &RecordingInit::new())
            .tool(&f.manifest.tools[0])
            .state;
        assert!(s.installed && s.legacy_layout);
    }
}
