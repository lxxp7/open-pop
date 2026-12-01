//! `dist/install.sh` already knows how to find a binary (variable `<TOOL>_BIN`, then
//! `dist/bin/<arch>/`, then `target/release/`, then `cargo build --release`).
//! This module mirrors that logic to tell **before** installing whether
//! it is feasible, and to give the script a binary chosen by the
//! manager through its environment variable.
//! Binaries published as releases ([`crate::release`]) arrive through the same
//! interface: [`ReleaseSource`](crate::release::ReleaseSource) announces that a
//! release publishes the port (`Availability::Release`), then, once the
//! binaries are downloaded and their SHA-256 sum verified, returns their path
//! (`Availability::Verified`): it is passed as is to `install.sh` via
//! `bin_env`. A local binary (variable, `dist/bin`, `target/release`) still takes
//! priority.

use crate::manifest::RustPort;
use crate::release::ReleaseInfo;
use crate::repo::Repo;
use serde::Serialize;
use std::collections::HashMap;
use std::ffi::{OsStr, OsString};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug)]
pub struct Host {
    pub arch: String,
    pub path: OsString,
    pub overrides: HashMap<String, OsString>,
}

impl Host {
    pub fn from_env() -> Host {
        Host {
            arch: std::env::consts::ARCH.to_string(),
            path: std::env::var_os("PATH").unwrap_or_default(),
            overrides: std::env::vars_os()
                .filter_map(|(k, v)| {
                    let k = k.into_string().ok()?;
                    k.ends_with("_BIN").then_some((k, v))
                })
                .collect(),
        }
    }
}

fn is_exec_file(p: &Path) -> bool {
    std::fs::metadata(p).is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
}

pub fn find_in_path(name: &str, path_var: &OsStr) -> Option<PathBuf> {
    std::env::split_paths(path_var)
        .filter(|d| d.is_absolute())
        .map(|d| d.join(name))
        .find(|p| is_exec_file(p))
}

pub trait BinarySource {
    fn locate(&self, port: &RustPort, arch: &str) -> Option<PathBuf>;

    fn release(&self, _port: &RustPort) -> Option<ReleaseInfo> {
        None
    }

    fn verified(&self, _port: &RustPort) -> Option<PathBuf> {
        None
    }
}

pub struct Chain<'a>(pub Vec<&'a dyn BinarySource>);

impl BinarySource for Chain<'_> {
    fn locate(&self, port: &RustPort, arch: &str) -> Option<PathBuf> {
        self.0.iter().find_map(|s| s.locate(port, arch))
    }

    fn release(&self, port: &RustPort) -> Option<ReleaseInfo> {
        self.0.iter().find_map(|s| s.release(port))
    }

    fn verified(&self, port: &RustPort) -> Option<PathBuf> {
        self.0.iter().find_map(|s| s.verified(port))
    }
}

pub struct LocalBinaries<'a> {
    pub repo: &'a Repo,
}

impl BinarySource for LocalBinaries<'_> {
    fn locate(&self, port: &RustPort, arch: &str) -> Option<PathBuf> {
        let prebuilt = self
            .repo
            .file(&format!("{}/dist/bin/{arch}/{}", port.crate_dir, port.bin));
        let built = self.repo.file(&format!("target/release/{}", port.bin));
        [prebuilt, built].into_iter().find(|p| is_exec_file(p))
    }
}

pub struct NoBinaries;

impl BinarySource for NoBinaries {
    fn locate(&self, _: &RustPort, _: &str) -> Option<PathBuf> {
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Availability {
    Env {
        path: PathBuf,
    },
    Prebuilt {
        path: PathBuf,
    },
    Release {
        tag: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        version: Option<String>,
    },
    Verified {
        path: PathBuf,
        tag: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        version: Option<String>,
    },
    Cargo {
        path: PathBuf,
    },
    Unavailable,
}

impl Availability {
    pub fn detect(source: &dyn BinarySource, port: &RustPort, host: &Host) -> Availability {
        if let Some(v) = host.overrides.get(&port.bin_env) {
            let path = PathBuf::from(v);
            if is_exec_file(&path) {
                return Availability::Env { path };
            }
        }
        if let Some(path) = source.locate(port, &host.arch) {
            return Availability::Prebuilt { path };
        }
        if let Some(r) = source.release(port) {
            return match source.verified(port) {
                Some(path) => Availability::Verified {
                    path,
                    tag: r.tag,
                    version: r.version,
                },
                None => Availability::Release {
                    tag: r.tag,
                    version: r.version,
                },
            };
        }
        match find_in_path("cargo", &host.path) {
            Some(path) => Availability::Cargo { path },
            None => Availability::Unavailable,
        }
    }

    pub fn usable(&self) -> bool {
        !matches!(self, Availability::Unavailable)
    }

    pub fn describe(&self) -> String {
        match self {
            Availability::Env { path } => format!("binary provided ({})", path.display()),
            Availability::Prebuilt { path } => {
                format!("ready release binary ({})", path.display())
            }
            Availability::Release { tag, .. } => {
                format!("binary from release {tag} (downloaded and SHA-256 verified)")
            }
            Availability::Verified { tag, path, .. } => {
                format!("binary from release {tag}, verified ({})", path.display())
            }
            Availability::Cargo { .. } => "local build (cargo)".to_string(),
            Availability::Unavailable => {
                "unavailable: neither a release binary nor cargo".to_string()
            }
        }
    }

    /// Binary to pass to the installer via `bin_env` (only a prebuilt one
    /// chosen by us; `Env` is already in the inherited environment).
    pub fn bin_override(&self) -> Option<&Path> {
        match self {
            Availability::Prebuilt { path } | Availability::Verified { path, .. } => Some(path),
            _ => None,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub struct Fixed(pub Option<PathBuf>);
    impl BinarySource for Fixed {
        fn locate(&self, _: &RustPort, _: &str) -> Option<PathBuf> {
            self.0.clone()
        }
    }

    fn port() -> RustPort {
        RustPort {
            key: "t-rs".into(),
            crate_dir: "crates/t".into(),
            bin: "t-bin".into(),
            extra_bins: vec![],
            bin_env: "T_BIN".into(),
            install_dir: "t-rs".into(),
            desktop_prefix: "p.t.rs".into(),
            services: vec![],
            conflicts: vec![],
        }
    }

    fn exe(dir: &Path, name: &str) -> PathBuf {
        let p = dir.join(name);
        std::fs::write(&p, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(0o755)).unwrap();
        p
    }

    #[test]
    fn detection_priority_env_prebuilt_cargo_unavailable() {
        let tmp = tempfile::tempdir().unwrap();
        let bin = exe(tmp.path(), "t-bin");
        let cargo_dir = tmp.path().join("bin");
        std::fs::create_dir(&cargo_dir).unwrap();
        exe(&cargo_dir, "cargo");
        let mut host = Host {
            arch: "x86_64".into(),
            path: cargo_dir.clone().into_os_string(),
            overrides: HashMap::new(),
        };
        let p = port();
        assert!(matches!(
            Availability::detect(&Fixed(None), &p, &host),
            Availability::Cargo { .. }
        ));
        assert_eq!(
            Availability::detect(&Fixed(Some(bin.clone())), &p, &host),
            Availability::Prebuilt { path: bin.clone() }
        );
        host.overrides
            .insert("T_BIN".into(), bin.clone().into_os_string());
        assert_eq!(
            Availability::detect(&Fixed(None), &p, &host),
            Availability::Env { path: bin.clone() }
        );
        // Variable pointing to a missing file: ignored, as `-x` would.
        host.overrides
            .insert("T_BIN".into(), "/nonexistent/x".into());
        host.path = OsString::new();
        let a = Availability::detect(&Fixed(None), &p, &host);
        assert_eq!(a, Availability::Unavailable);
        assert!(!a.usable());
    }

    #[test]
    fn local_binaries_look_in_dist_then_target() {
        let tmp = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(tmp.path().join("apps")).unwrap();
        std::fs::write(tmp.path().join("manifest.json"), "{}").unwrap();
        let repo = Repo::at(tmp.path()).unwrap();
        let src = LocalBinaries { repo: &repo };
        let p = port();
        assert_eq!(src.locate(&p, "x86_64"), None);
        std::fs::create_dir_all(tmp.path().join("target/release")).unwrap();
        let built = exe(&tmp.path().join("target/release"), "t-bin");
        assert_eq!(src.locate(&p, "x86_64"), Some(built));
        std::fs::create_dir_all(tmp.path().join("crates/t/dist/bin/x86_64")).unwrap();
        let pre = exe(&tmp.path().join("crates/t/dist/bin/x86_64"), "t-bin");
        assert_eq!(src.locate(&p, "x86_64"), Some(pre));
        assert!(src.locate(&p, "aarch64").is_some());
    }
}
