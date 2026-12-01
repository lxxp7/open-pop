use crate::manifest::{Manifest, ManifestError, RustPort};
use crate::paths::Paths;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Repo {
    pub root: PathBuf,
}

pub fn is_repo(dir: &Path) -> bool {
    dir.join("manifest.json").is_file()
}

impl Repo {
    pub fn at(root: impl Into<PathBuf>) -> Option<Repo> {
        let root = root.into();
        is_repo(&root).then_some(Repo { root })
    }

    /// Finds the repository. `Err` if an explicit path (option or variable) is
    /// invalid: a user request is never silently ignored.
    pub fn locate(
        explicit: Option<&Path>,
        env_var: Option<&Path>,
        exe: Option<&Path>,
        paths: &Paths,
    ) -> Result<Option<Repo>, String> {
        for (label, p) in [("--repo", explicit), ("POP_MANAGER_REPO", env_var)] {
            if let Some(p) = p {
                return Repo::at(p).map(Some).ok_or_else(|| {
                    format!(
                        "{label}: {} is not a repository (manifest.json missing)",
                        p.display()
                    )
                });
            }
        }
        if let Some(exe) = exe {
            if let Some(r) = exe.ancestors().skip(1).take(4).find_map(Repo::at) {
                return Ok(Some(r));
            }
        }
        Ok(Repo::at(paths.repo()).or_else(|| Repo::at(paths.legacy_repo())))
    }

    pub fn file(&self, rel: &str) -> PathBuf {
        self.root.join(rel)
    }

    pub fn manifest(&self) -> Result<Manifest, ManifestError> {
        Manifest::load(&self.file("manifest.json"))
    }

    pub fn crate_version(&self, port: &RustPort) -> Option<String> {
        let text = std::fs::read_to_string(self.file(&port.cargo_toml_rel())).ok()?;
        cargo_version(&text)
    }
}

/// First line `version = "x.y.z"` of the `[package]` section (ignores
/// `version.workspace = true`). Deliberately minimal parsing, identical to
/// that of `dist/install.sh`.
pub fn cargo_version(cargo_toml: &str) -> Option<String> {
    let mut in_package = false;
    for raw in cargo_toml.lines() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.starts_with('[') && line.ends_with(']') {
            in_package = line == "[package]";
        } else if in_package {
            if let Some((k, v)) = line.split_once('=') {
                if k.trim() == "version" {
                    let v = v.trim().trim_matches(['"', '\'']);
                    return (!v.is_empty()).then(|| v.to_string());
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_package_version_only() {
        let t = "[workspace]\nversion = \"9\"\n[package]\nname = \"x\"\n# c\nversion = \"1.3.1\" # note\n[dependencies]\nversion = \"7\"\n";
        assert_eq!(cargo_version(t).as_deref(), Some("1.3.1"));
        assert_eq!(cargo_version("[package]\nversion.workspace = true\n"), None);
        assert_eq!(cargo_version("[package]\nname='a'\n"), None);
    }

    #[test]
    fn locate_prefers_explicit_and_rejects_bad_paths() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::new(tmp.path().join("home"));
        let bad = tmp.path().join("nope");
        assert!(Repo::locate(Some(&bad), None, None, &paths).is_err());
        assert!(Repo::locate(None, Some(&bad), None, &paths).is_err());
        assert_eq!(Repo::locate(None, None, None, &paths).unwrap(), None);

        let root = tmp.path().join("checkout");
        std::fs::create_dir_all(root.join("apps")).unwrap();
        std::fs::write(root.join("manifest.json"), "{}").unwrap();
        let found = Repo::locate(Some(&root), None, None, &paths)
            .unwrap()
            .unwrap();
        assert_eq!(found.root, root);
        let exe = root.join("target/release/cosmic-pop-manager");
        let found = Repo::locate(None, None, Some(&exe), &paths)
            .unwrap()
            .unwrap();
        assert_eq!(found.root, root);
    }
}
