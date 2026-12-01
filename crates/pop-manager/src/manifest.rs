//! Every manifest string used to build a path, a unit name or an argument
//! is validated at load time ([`is_plain`]): it may not contain a separator,
//! `..`, or start with `-`. Nothing from the manifest is ever interpreted by a
//! shell nor can escape the install directories.

use serde::{Deserialize, Serialize};
use std::fmt;
use std::path::Path;

pub const EMBEDDED: &str = include_str!("../../../manifest.json");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Gen {
    V1,
    V2,
}

impl Gen {
    pub const ALL: [Gen; 2] = [Gen::V1, Gen::V2];

    pub fn as_str(self) -> &'static str {
        match self {
            Gen::V1 => "v1",
            Gen::V2 => "v2",
        }
    }

    pub fn parse(s: &str) -> Option<Gen> {
        match s {
            "v1" => Some(Gen::V1),
            "v2" => Some(Gen::V2),
            _ => None,
        }
    }

    pub fn other(self) -> Gen {
        match self {
            Gen::V1 => Gen::V2,
            Gen::V2 => Gen::V1,
        }
    }
}

impl fmt::Display for Gen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestError(pub String);

impl fmt::Display for ManifestError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "invalid manifest: {}", self.0)
    }
}

impl std::error::Error for ManifestError {}

fn err<T>(msg: impl Into<String>) -> Result<T, ManifestError> {
    Err(ManifestError(msg.into()))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Legacy {
    pub dir: String,
    pub install_dir: String,
    pub desktop_prefix: String,
    pub services: Vec<String>,
}

impl Legacy {
    pub fn installer_rel(&self) -> String {
        format!("apps/{}/install.sh", self.dir)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RustPort {
    pub key: String,
    pub crate_dir: String,
    pub bin: String,
    pub extra_bins: Vec<String>,
    pub bin_env: String,
    pub install_dir: String,
    pub desktop_prefix: String,
    pub services: Vec<String>,
    pub conflicts: Vec<String>,
}

impl RustPort {
    pub fn installer_rel(&self) -> String {
        format!("{}/dist/install.sh", self.crate_dir)
    }

    pub fn cargo_toml_rel(&self) -> String {
        format!("{}/Cargo.toml", self.crate_dir)
    }

    pub fn all_bins(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.bin.as_str()).chain(self.extra_bins.iter().map(String::as_str))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tool {
    pub key: String,
    pub name: String,
    pub description: String,
    pub category: String,
    pub v1: Option<Legacy>,
    pub v2: Option<RustPort>,
}

impl Tool {
    pub fn has(&self, g: Gen) -> bool {
        match g {
            Gen::V1 => self.v1.is_some(),
            Gen::V2 => self.v2.is_some(),
        }
    }

    pub fn install_dir(&self, g: Gen) -> Option<&str> {
        match g {
            Gen::V1 => self.v1.as_ref().map(|l| l.install_dir.as_str()),
            Gen::V2 => self.v2.as_ref().map(|p| p.install_dir.as_str()),
        }
    }

    pub fn desktop_prefix(&self, g: Gen) -> Option<&str> {
        match g {
            Gen::V1 => self.v1.as_ref().map(|l| l.desktop_prefix.as_str()),
            Gen::V2 => self.v2.as_ref().map(|p| p.desktop_prefix.as_str()),
        }
    }

    pub fn services(&self, g: Gen) -> &[String] {
        match g {
            Gen::V1 => self.v1.as_ref().map_or(&[], |l| &l.services),
            Gen::V2 => self.v2.as_ref().map_or(&[], |p| &p.services),
        }
    }

    pub fn installer_rel(&self, g: Gen) -> Option<String> {
        match g {
            Gen::V1 => self.v1.as_ref().map(Legacy::installer_rel),
            Gen::V2 => self.v2.as_ref().map(RustPort::installer_rel),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Manifest {
    pub tools: Vec<Tool>,
}

#[derive(Deserialize)]
struct RawManifest {
    tools: Vec<RawTool>,
}

#[derive(Deserialize)]
struct RawTool {
    key: String,
    #[serde(default = "default_category")]
    category: String,
    #[serde(default)]
    kind: Option<String>,
    #[serde(default)]
    v1: Option<bool>,
    #[serde(default)]
    dir: Option<String>,
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    install_dir: Option<String>,
    #[serde(default)]
    desktop_prefix: Option<String>,
    #[serde(default)]
    services: Vec<String>,
    #[serde(default)]
    rust: Option<RawRust>,
}

#[derive(Deserialize)]
struct RawRust {
    key: String,
    #[serde(rename = "crate")]
    crate_dir: String,
    bin: String,
    #[serde(default)]
    extra_bins: Vec<String>,
    bin_env: String,
    install_dir: String,
    desktop_prefix: String,
    #[serde(default)]
    services: Vec<String>,
    #[serde(default)]
    conflicts: RawConflicts,
}

#[derive(Deserialize, Default)]
struct RawConflicts {
    #[serde(default)]
    services: Vec<String>,
}

fn default_category() -> String {
    "apps".to_string()
}

/// Is `s` a "plain" name: a single path component, without `..`, not
/// starting with `-` or `.`, made of `[A-Za-z0-9._+-]`?
pub fn is_plain(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && !s.starts_with(['-', '.'])
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '+' | '-'))
}

fn is_unit(s: &str) -> bool {
    is_plain(s) && (s.ends_with(".service") || s.ends_with(".timer"))
}

fn is_env_name(s: &str) -> bool {
    !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
        && !s.starts_with(|c: char| c.is_ascii_digit())
}

/// Relative path made of plain components (`crates/tabletd`).
fn is_rel_path(s: &str) -> bool {
    !s.is_empty() && s.split('/').all(is_plain)
}

fn check_plain(what: &str, key: &str, v: &str) -> Result<(), ManifestError> {
    if is_plain(v) {
        Ok(())
    } else {
        err(format!("{key}: {what} \"{v}\" is not a plain name"))
    }
}

fn check_units(key: &str, units: &[String]) -> Result<(), ManifestError> {
    for u in units {
        if !is_unit(u) {
            return err(format!("{key}: invalid unit \"{u}\""));
        }
    }
    Ok(())
}

impl Manifest {
    pub fn parse(json: &str) -> Result<Manifest, ManifestError> {
        let raw: RawManifest =
            serde_json::from_str(json).map_err(|e| ManifestError(e.to_string()))?;
        let mut tools: Vec<Tool> = Vec::new();
        for r in raw.tools {
            if r.kind.as_deref() == Some("rust") {
                continue;
            }
            tools.push(Self::build_tool(r)?);
        }
        let mut keys: Vec<&str> = Vec::new();
        for t in &tools {
            keys.push(&t.key);
            if let Some(p) = &t.v2 {
                keys.push(&p.key);
            }
        }
        keys.sort_unstable();
        if let Some(w) = keys.windows(2).find(|w| w[0] == w[1]) {
            return err(format!("duplicate key: {}", w[0]));
        }
        Ok(Manifest { tools })
    }

    fn build_tool(r: RawTool) -> Result<Tool, ManifestError> {
        check_plain("key", &r.key, &r.key)?;
        let no_v1 = r.v1 == Some(false);
        let v1 = match (r.dir, r.install_dir, r.desktop_prefix) {
            _ if no_v1 => None,
            (Some(dir), Some(install_dir), Some(desktop_prefix)) => {
                check_plain("directory", &r.key, &dir)?;
                check_plain("install_dir", &r.key, &install_dir)?;
                check_plain("desktop_prefix", &r.key, &desktop_prefix)?;
                check_units(&r.key, &r.services)?;
                Some(Legacy {
                    dir,
                    install_dir,
                    desktop_prefix,
                    services: r.services,
                })
            }
            _ => None,
        };
        let v2 = r.rust.map(|p| Self::build_port(&r.key, p)).transpose()?;
        if v1.is_none() && v2.is_none() {
            return err(format!("{}: no generation declared", r.key));
        }
        if let (Some(a), Some(b)) = (&v1, &v2) {
            if a.install_dir == b.install_dir || a.desktop_prefix == b.desktop_prefix {
                return err(format!("{}: v1 and v2 must have distinct locations", r.key));
            }
        }
        Ok(Tool {
            key: r.key,
            name: r.name,
            description: r.description,
            category: r.category,
            v1,
            v2,
        })
    }

    fn build_port(tool: &str, p: RawRust) -> Result<RustPort, ManifestError> {
        check_plain("port key", tool, &p.key)?;
        if !is_rel_path(&p.crate_dir) {
            return err(format!("{tool}: invalid crate \"{}\"", p.crate_dir));
        }
        check_plain("binary", tool, &p.bin)?;
        for b in &p.extra_bins {
            check_plain("companion binary", tool, b)?;
        }
        if !is_env_name(&p.bin_env) {
            return err(format!("{tool}: invalid bin_env \"{}\"", p.bin_env));
        }
        check_plain("install_dir", tool, &p.install_dir)?;
        check_plain("desktop_prefix", tool, &p.desktop_prefix)?;
        check_units(tool, &p.services)?;
        check_units(tool, &p.conflicts.services)?;
        Ok(RustPort {
            key: p.key,
            crate_dir: p.crate_dir,
            bin: p.bin,
            extra_bins: p.extra_bins,
            bin_env: p.bin_env,
            install_dir: p.install_dir,
            desktop_prefix: p.desktop_prefix,
            services: p.services,
            conflicts: p.conflicts.services,
        })
    }

    pub fn load(path: &Path) -> Result<Manifest, ManifestError> {
        let text = std::fs::read_to_string(path)
            .map_err(|e| ManifestError(format!("{}: {e}", path.display())))?;
        Self::parse(&text)
    }

    pub fn embedded() -> Manifest {
        Self::parse(EMBEDDED).unwrap_or(Manifest { tools: Vec::new() })
    }

    /// Resolves a name typed by the user: tool key (`tablet-mode`) or port key
    /// (`tablet-mode-rs`, which then forces generation v2). The name
    /// is never used as is: only the manifest entry is.
    pub fn resolve(&self, name: &str) -> Option<(&Tool, Option<Gen>)> {
        if let Some(t) = self.tools.iter().find(|t| t.key == name) {
            return Some((t, None));
        }
        self.tools
            .iter()
            .find(|t| t.v2.as_ref().is_some_and(|p| p.key == name))
            .map(|t| (t, Some(Gen::V2)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINI: &str = r#"{"tools":[
      {"key":"a","name":"A","dir":"a","install_dir":"ia","desktop_prefix":"p.a","services":["a.service"],
       "rust":{"key":"a-rs","crate":"crates/a","bin":"a-bin","bin_env":"A_BIN","install_dir":"ia-rs",
               "desktop_prefix":"p.a.rs","services":["a-rs.service"],"conflicts":{"services":["a.service"]}}},
      {"key":"a-rs","kind":"rust","name":"alias","path":"crates/a/dist","crate":"crates/a"}
    ]}"#;

    #[test]
    fn a_tool_flagged_v1_false_has_only_a_rust_port() {
        let json = MINI.replacen("\"key\":\"a\",", "\"key\":\"a\",\"v1\":false,", 1);
        let m = Manifest::parse(&json).unwrap();
        let t = &m.tools[0];
        assert!(t.v1.is_none() && t.v2.is_some());
        let same = json.replace("\"ia-rs\"", "\"ia\"");
        assert!(Manifest::parse(&same).is_ok());
    }

    #[test]
    fn embedded_manifest_is_valid() {
        let m = Manifest::parse(EMBEDDED).expect("valid embedded manifest");
        assert!(m.tools.len() >= 8);
    }

    #[test]
    fn parses_both_generations_and_skips_alias() {
        let m = Manifest::parse(MINI).unwrap();
        assert_eq!(m.tools.len(), 1);
        let t = &m.tools[0];
        assert!(t.has(Gen::V1) && t.has(Gen::V2));
        assert_eq!(t.v2.as_ref().unwrap().conflicts, ["a.service"]);
        assert_eq!(
            t.installer_rel(Gen::V2).as_deref(),
            Some("crates/a/dist/install.sh")
        );
        assert_eq!(
            t.installer_rel(Gen::V1).as_deref(),
            Some("apps/a/install.sh")
        );
    }

    #[test]
    fn resolve_by_tool_or_port_key() {
        let m = Manifest::parse(MINI).unwrap();
        assert_eq!(m.resolve("a").map(|(_, g)| g), Some(None));
        assert_eq!(m.resolve("a-rs").map(|(_, g)| g), Some(Some(Gen::V2)));
        assert!(m.resolve("../etc").is_none());
        assert!(m.resolve("a; rm -rf ~").is_none());
    }

    #[test]
    fn rejects_unsafe_names() {
        for (field, bad) in [
            ("\"install_dir\":\"ia\"", "\"install_dir\":\"../x\""),
            ("\"install_dir\":\"ia\"", "\"install_dir\":\"/abs\""),
            ("\"install_dir\":\"ia\"", "\"install_dir\":\"-rf\""),
            ("crates/a", "crates/../a"),
            ("crates/a", "/crates/a"),
            ("A_BIN", "a bin"),
            ("a-rs.service", "a rs.service"),
        ] {
            let json = MINI.replacen(field, bad, 1);
            assert!(Manifest::parse(&json).is_err(), "devrait refuser {bad}");
        }
    }

    #[test]
    fn rejects_duplicate_keys_and_shared_locations() {
        let dup = MINI.replace("\"key\":\"a-rs\",\"crate\"", "\"key\":\"a\",\"crate\"");
        assert!(Manifest::parse(&dup).is_err());
        let same = MINI.replace("\"ia-rs\"", "\"ia\"");
        assert!(Manifest::parse(&same).is_err());
    }
}
