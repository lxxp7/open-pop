//! Every manifest string used to build a path, a unit name or an argument
//! is validated at load time ([`is_plain`]): it may not contain a separator,
//! `..`, or start with `-`. Nothing from the manifest is ever interpreted by a
//! shell nor can escape the install directories.

use serde::Deserialize;
use std::fmt;
use std::path::Path;

pub const EMBEDDED: &str = include_str!("../../../manifest.json");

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
pub struct RustPort {
    pub key: String,
    pub crate_dir: String,
    pub bin: String,
    pub extra_bins: Vec<String>,
    pub bin_env: String,
    pub install_dir: String,
    pub desktop_prefix: String,
    pub services: Vec<String>,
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
    pub port: RustPort,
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
    name: String,
    #[serde(default)]
    description: String,
    rust: RawRust,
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
            check_plain("key", &r.key, &r.key)?;
            let port = Self::build_port(&r.key, r.rust)?;
            tools.push(Tool {
                key: r.key,
                name: r.name,
                description: r.description,
                category: r.category,
                port,
            });
        }
        let mut keys: Vec<&str> = Vec::new();
        for t in &tools {
            keys.push(&t.key);
            keys.push(&t.port.key);
        }
        keys.sort_unstable();
        if let Some(w) = keys.windows(2).find(|w| w[0] == w[1]) {
            return err(format!("duplicate key: {}", w[0]));
        }
        Ok(Manifest { tools })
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
        Ok(RustPort {
            key: p.key,
            crate_dir: p.crate_dir,
            bin: p.bin,
            extra_bins: p.extra_bins,
            bin_env: p.bin_env,
            install_dir: p.install_dir,
            desktop_prefix: p.desktop_prefix,
            services: p.services,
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
    /// (`tablet-mode-rs`). The name is never used as is: only the manifest
    /// entry is.
    pub fn resolve(&self, name: &str) -> Option<&Tool> {
        self.tools
            .iter()
            .find(|t| t.key == name)
            .or_else(|| self.tools.iter().find(|t| t.port.key == name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MINI: &str = r#"{"tools":[
      {"key":"a","name":"A",
       "rust":{"key":"a-rs","crate":"crates/a","bin":"a-bin","bin_env":"A_BIN","install_dir":"ia-rs",
               "desktop_prefix":"p.a.rs","services":["a-rs.service"]}}
    ]}"#;

    #[test]
    fn embedded_manifest_is_valid() {
        let m = Manifest::parse(EMBEDDED).expect("valid embedded manifest");
        assert!(m.tools.len() >= 8);
    }

    #[test]
    fn parses_a_tool() {
        let m = Manifest::parse(MINI).unwrap();
        assert_eq!(m.tools.len(), 1);
        let t = &m.tools[0];
        assert_eq!(t.port.installer_rel(), "crates/a/dist/install.sh");
    }

    #[test]
    fn resolve_by_tool_or_port_key() {
        let m = Manifest::parse(MINI).unwrap();
        assert_eq!(m.resolve("a").map(|t| t.key.as_str()), Some("a"));
        assert_eq!(m.resolve("a-rs").map(|t| t.key.as_str()), Some("a"));
        assert!(m.resolve("../etc").is_none());
        assert!(m.resolve("a; rm -rf ~").is_none());
    }

    #[test]
    fn rejects_unsafe_names() {
        for (field, bad) in [
            ("\"install_dir\":\"ia-rs\"", "\"install_dir\":\"../x\""),
            ("\"install_dir\":\"ia-rs\"", "\"install_dir\":\"/abs\""),
            ("\"install_dir\":\"ia-rs\"", "\"install_dir\":\"-rf\""),
            ("crates/a", "crates/../a"),
            ("crates/a", "/crates/a"),
            ("A_BIN", "a bin"),
            ("a-rs.service", "a rs.service"),
        ] {
            let json = MINI.replacen(field, bad, 1);
            assert!(Manifest::parse(&json).is_err(), "should refuse {bad}");
        }
    }

    #[test]
    fn rejects_duplicate_keys() {
        let dup = MINI.replace("\"key\":\"a-rs\"", "\"key\":\"a\"");
        assert!(Manifest::parse(&dup).is_err());
    }
}
