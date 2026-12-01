//! Read-only: only `systemctl is-*` queries are made,
//! and only for units whose file exists.

use crate::init::Init;
use crate::manifest::{Gen, Manifest, Tool};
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
pub struct GenState {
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Active {
    V1,
    V2,
    Both,
    None,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct ToolStatus {
    pub key: String,
    pub name: String,
    pub description: String,
    pub category: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub port_key: Option<String>,
    pub v1: Option<GenState>,
    pub v2: Option<GenState>,
    pub active: Active,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recommended: Option<Gen>,
}

impl ToolStatus {
    pub fn gen(&self, g: Gen) -> Option<&GenState> {
        match g {
            Gen::V1 => self.v1.as_ref(),
            Gen::V2 => self.v2.as_ref(),
        }
    }

    pub fn installed(&self, g: Gen) -> bool {
        self.gen(g).is_some_and(|s| s.installed)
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

fn python_outdated(repo: &Repo, dir: &str, installed: &Path) -> bool {
    let src = repo.file(&format!("apps/{dir}"));
    let Ok(entries) = fs::read_dir(&src) else {
        return false;
    };
    for e in entries.flatten() {
        let name = e.file_name();
        if !name.to_string_lossy().ends_with(".py") {
            continue;
        }
        match (fs::read(e.path()), fs::read(installed.join(&name))) {
            (Ok(a), Ok(b)) if a == b => {}
            _ => return true,
        }
    }
    false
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

    fn gen_state(&self, tool: &Tool, g: Gen) -> Option<GenState> {
        let mut dst = self.paths.tool_dir(tool, g)?;
        let mut legacy_layout = false;
        if g == Gen::V2 && !is_dir(&dst) {
            if let Some(old) = self.paths.legacy_v2_dir(tool).filter(|d| is_real_dir(d)) {
                dst = old;
                legacy_layout = true;
            }
        }
        let installed = is_dir(&dst);
        let units = if installed {
            self.units(tool.services(g))
        } else {
            Vec::new()
        };
        let running = units.iter().any(|u| u.enabled || u.active);
        let mut st = GenState {
            installed,
            path: dst.clone(),
            legacy_layout,
            version: None,
            available_version: None,
            outdated: false,
            units,
            running,
            availability: None,
        };
        match (g, &tool.v1, &tool.v2) {
            (Gen::V1, Some(l), _) => {
                st.outdated =
                    installed && self.repo.is_some_and(|r| python_outdated(r, &l.dir, &dst));
            }
            (Gen::V2, _, Some(p)) => {
                if installed {
                    st.version = fs::read_to_string(dst.join("VERSION"))
                        .ok()
                        .map(|s| s.trim().to_string())
                        .filter(|s| !s.is_empty());
                }
                // The published release is authoritative when known: the repository may
                // have moved on without a matching binary existing.
                st.available_version = self
                    .source
                    .release(p)
                    .and_then(|r| r.version)
                    .or_else(|| self.repo.and_then(|r| r.crate_version(p)));
                st.outdated = installed
                    && match (&st.available_version, &st.version) {
                        (None, _) => false,
                        (Some(_), None) => true,
                        (Some(a), Some(i)) => a != i,
                    };
                st.availability = Some(Availability::detect(self.source, p, self.host));
            }
            _ => unreachable!("gen_state is only called for a declared generation"),
        }
        Some(st)
    }

    pub fn tool(&self, tool: &Tool) -> ToolStatus {
        let v1 = self.gen_state(tool, Gen::V1);
        let v2 = self.gen_state(tool, Gen::V2);
        let inst = |s: &Option<GenState>| s.as_ref().is_some_and(|s| s.installed);
        let run = |s: &Option<GenState>| s.as_ref().is_some_and(|s| s.installed && s.running);
        let active = match (inst(&v1), inst(&v2)) {
            (false, false) => Active::None,
            (true, false) => Active::V1,
            (false, true) => Active::V2,
            (true, true) => match (run(&v1), run(&v2)) {
                (false, true) => Active::V2,
                (true, false) => Active::V1,
                _ => Active::Both,
            },
        };
        let v2_ok = self.repo.is_some()
            && v2
                .as_ref()
                .and_then(|s| s.availability.as_ref())
                .is_some_and(Availability::usable);
        let recommended = if v2_ok {
            Some(Gen::V2)
        } else if v1.is_some() {
            Some(Gen::V1)
        } else {
            None
        };
        ToolStatus {
            key: tool.key.clone(),
            name: tool.name.clone(),
            description: tool.description.clone(),
            category: tool.category.clone(),
            port_key: tool.v2.as_ref().map(|p| p.key.clone()),
            v1,
            v2,
            active,
            recommended,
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
      {"key":"a","name":"A","dir":"a","install_dir":"ia","desktop_prefix":"p.a","services":["a.service"],
       "rust":{"key":"a-rs","crate":"crates/a","bin":"a-bin","bin_env":"A_BIN","install_dir":"ia-rs",
               "desktop_prefix":"p.a.rs","services":["a-rs.service"],"conflicts":{"services":["a.service"]}}},
      {"key":"solo","name":"S","dir":"s","install_dir":"is","desktop_prefix":"p.s","services":[]}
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
        fs::create_dir_all(repo_root.join("apps/a")).unwrap();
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
        assert_eq!(st.active, Active::None);
        assert!(!st.installed(Gen::V1) && !st.installed(Gen::V2));
        assert_eq!(
            st.v2.as_ref().unwrap().available_version.as_deref(),
            Some("2.0.0")
        );
        assert_eq!(st.recommended, Some(Gen::V1));
        assert!(init.calls().is_empty());
    }

    #[test]
    fn v2_version_marker_drives_outdated() {
        let f = fx();
        let init = RecordingInit::new();
        let dir = f.paths.share().join("ia-rs");
        fs::create_dir_all(&dir).unwrap();
        let t = &f.manifest.tools[0];
        assert!(probe(&f, &init).tool(t).v2.unwrap().outdated);
        fs::write(dir.join("VERSION"), "1.0.0\n").unwrap();
        let s = probe(&f, &init).tool(t).v2.unwrap();
        assert_eq!((s.version.as_deref(), s.outdated), (Some("1.0.0"), true));
        fs::write(dir.join("VERSION"), "2.0.0\n").unwrap();
        assert!(!probe(&f, &init).tool(t).v2.unwrap().outdated);
        let p = Probe {
            repo: None,
            ..probe(&f, &init)
        };
        assert!(!p.tool(t).v2.unwrap().outdated);
    }

    #[test]
    fn python_outdated_compares_py_files() {
        let f = fx();
        let init = RecordingInit::new();
        let inst = f.paths.share().join("ia");
        fs::create_dir_all(&inst).unwrap();
        fs::write(f.repo.file("apps/a/main.py"), "print(1)").unwrap();
        let t = &f.manifest.tools[0];
        assert!(
            probe(&f, &init).tool(t).v1.unwrap().outdated,
            "missing file"
        );
        fs::write(inst.join("main.py"), "print(1)").unwrap();
        assert!(!probe(&f, &init).tool(t).v1.unwrap().outdated);
        fs::write(inst.join("main.py"), "print(0)").unwrap();
        assert!(probe(&f, &init).tool(t).v1.unwrap().outdated);
    }

    #[test]
    fn active_generation_follows_running_units() {
        let f = fx();
        let t = &f.manifest.tools[0];
        for d in ["ia", "ia-rs"] {
            fs::create_dir_all(f.paths.share().join(d)).unwrap();
        }
        for u in ["a.service", "a-rs.service"] {
            fs::write(f.paths.unit_dir().join(u), "").unwrap();
        }
        let both = probe(&f, &RecordingInit::new()).tool(t);
        assert_eq!(both.active, Active::Both);
        let v2 = probe(&f, &RecordingInit::new().with_running("a-rs.service")).tool(t);
        assert_eq!(v2.active, Active::V2);
        assert!(v2.v2.unwrap().running);
        let v1 = probe(&f, &RecordingInit::new().with_running("a.service")).tool(t);
        assert_eq!(v1.active, Active::V1);
    }

    #[test]
    fn units_are_only_queried_when_their_file_exists() {
        let f = fx();
        let init = RecordingInit::new().with_running("a-rs.service");
        fs::create_dir_all(f.paths.share().join("ia-rs")).unwrap();
        let s = probe(&f, &init).tool(&f.manifest.tools[0]).v2.unwrap();
        assert!(s.units.is_empty() && !s.running);
    }

    #[test]
    fn service_less_tool_has_no_v2() {
        let f = fx();
        let st = probe(&f, &RecordingInit::new()).tool(&f.manifest.tools[1]);
        assert!(st.v2.is_none() && st.port_key.is_none());
        assert_eq!(st.recommended, Some(Gen::V1));
    }
}
