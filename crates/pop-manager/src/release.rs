//! The repository is private: no anonymous download. The GitHub CLI
//! (`gh`) is used, already required to clone the repository and authenticated on each device.
//! Everything goes through [`Runner`] (direct argv, never a shell), hence through a fake
//! in tests.
//!
//! # Release format
//!
//! - tag `v<major>.<minor>.<patch>` (`v2.0.0`);
//! - one asset `<binary>-x86_64` per binary (`cosmic-app-organizer-x86_64`…);
//! - `VERSIONS`: one line `<binary> <version>` per binary (the version of the
//!   `Cargo.toml` it comes from);
//! - `SHA256SUMS`: in `sha256sum` format, covering **all** the other
//!   assets, `VERSIONS` included. `scripts/make-release.sh` produces this set.
//!
//! # Guarantees
//!
//! - nothing is installed or run before the SHA-256 sum of **each**
//!   asset has been verified; an asset missing from `SHA256SUMS`, missing from the
//!   download or with a different sum is a flat refusal;
//! - the tag and asset names are validated by a strict grammar before
//!   being passed to `gh`; targets come after `--`;
//! - the download happens in a private working directory (mode 0700),
//!   removed at the end; verified binaries are placed there as 0755 under
//!   `bin/<binary>`, from where `dist/install.sh` installs them (variable `<TOOL>_BIN`).

use crate::manifest::{is_plain, RustPort};
use crate::paths::Paths;
use crate::runner::{Cmd, Runner};
use crate::sha256;
use crate::source::BinarySource;
use crate::sync::REPO_SLUG;
use std::collections::BTreeMap;
use std::fmt;
use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::{Path, PathBuf};

pub const ARCH: &str = "x86_64";
pub const SUMS_ASSET: &str = "SHA256SUMS";
pub const VERSIONS_ASSET: &str = "VERSIONS";

pub fn asset_name(bin: &str) -> String {
    format!("{bin}-{ARCH}")
}

pub fn is_valid_tag(s: &str) -> bool {
    let Some(rest) = s.strip_prefix('v') else {
        return false;
    };
    let parts: Vec<&str> = rest.split('.').collect();
    s.len() <= 32
        && parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.len() <= 9 && p.bytes().all(|b| b.is_ascii_digit()))
}

fn is_version(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'+' | b'-' | b'_'))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReleaseError {
    UnsupportedArch(String),
    GhMissing,
    NotAuthenticated,
    NoRelease,
    Gh(String),
    BadTag(String),
    BadMetadata(String),
    Missing(String),
    Mismatch {
        asset: String,
        expected: String,
        actual: String,
    },
    Io(String),
}

impl fmt::Display for ReleaseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ReleaseError::UnsupportedArch(a) => {
                write!(f, "architecture {a}: releases only publish {ARCH} binaries")
            }
            ReleaseError::GhMissing => f.write_str(
                "GitHub CLI missing: sudo apt install gh (the repository is private, \
                 binaries are downloaded with it)",
            ),
            ReleaseError::NotAuthenticated => {
                f.write_str("GitHub CLI not authenticated: run \"gh auth login\"")
            }
            ReleaseError::NoRelease => f.write_str(
                "no release published on the repository: nothing to download \
                 (publish one with scripts/make-release.sh --publish)",
            ),
            ReleaseError::Gh(m) => write!(f, "gh: {m}"),
            ReleaseError::BadTag(t) => {
                write!(f, "unexpected release tag: \"{t}\" (vX.Y.Z expected)")
            }
            ReleaseError::BadMetadata(m) => write!(f, "invalid release: {m}"),
            ReleaseError::Missing(a) => write!(
                f,
                "asset \"{a}\" missing from the release: installation refused"
            ),
            ReleaseError::Mismatch { asset, .. } => write!(
                f,
                "SHA-256 sum of \"{asset}\" differs from the published one: \
                 file rejected, nothing is installed"
            ),
            ReleaseError::Io(m) => f.write_str(m),
        }
    }
}

impl std::error::Error for ReleaseError {}

pub struct WorkDir {
    path: PathBuf,
}

impl WorkDir {
    /// Creates `<parent>/dl-<pid>-<n>` with 0700; an already-taken name is refused by
    /// `mkdir` itself (no race possible), so another one is tried.
    pub fn create(parent: &Path) -> io::Result<WorkDir> {
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(parent)?;
        for n in 0..1000u32 {
            let path = parent.join(format!("dl-{}-{n}", std::process::id()));
            match fs::DirBuilder::new().mode(0o700).create(&path) {
                Ok(()) => return Ok(WorkDir { path }),
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(io::Error::other("cannot create a working directory"))
    }

    pub fn path(&self) -> &Path {
        &self.path
    }
}

impl Drop for WorkDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn gh(args: &[&str]) -> Cmd {
    let mut argv = vec!["gh".to_string()];
    argv.extend(args.iter().map(|a| a.to_string()));
    Cmd {
        argv,
        cwd: None,
        // Never a question or decoration: the output is read by the program.
        env: [
            ("GH_PROMPT_DISABLED", "1"),
            ("NO_COLOR", "1"),
            ("GH_NO_UPDATE_NOTIFIER", "1"),
            ("LC_ALL", "C"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect(),
    }
}

fn run(
    runner: &dyn Runner,
    cmd: &Cmd,
    log: &mut dyn FnMut(&str),
) -> Result<(i32, Vec<String>), ReleaseError> {
    let mut lines = Vec::new();
    match runner.run(cmd, &mut |l| {
        log(&format!("{l}\n"));
        lines.push(l.to_string());
    }) {
        Ok(code) => Ok((code, lines)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Err(ReleaseError::GhMissing),
        Err(e) => Err(ReleaseError::Gh(e.to_string())),
    }
}

fn last_line(lines: &[String]) -> String {
    lines
        .iter()
        .rev()
        .find(|l| !l.trim().is_empty())
        .cloned()
        .unwrap_or_else(|| "failure".to_string())
}

fn parse_sums(text: &str) -> Result<BTreeMap<String, String>, ReleaseError> {
    let bad = |l: &str| ReleaseError::BadMetadata(format!("{SUMS_ASSET}: unreadable line \"{l}\""));
    let mut out = BTreeMap::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let (digest, rest) = line.split_once(' ').ok_or_else(|| bad(line))?;
        let name = rest.strip_prefix(' ').or_else(|| rest.strip_prefix('*'));
        let name = name.ok_or_else(|| bad(line))?;
        if !sha256::is_hex_digest(digest) || !is_plain(name) {
            return Err(bad(line));
        }
        if out
            .insert(name.to_string(), digest.to_ascii_lowercase())
            .is_some()
        {
            return Err(ReleaseError::BadMetadata(format!(
                "{SUMS_ASSET}: \"{name}\" appears twice"
            )));
        }
    }
    if out.is_empty() {
        return Err(ReleaseError::BadMetadata(format!("{SUMS_ASSET} is empty")));
    }
    Ok(out)
}

fn parse_versions(text: &str) -> Result<BTreeMap<String, String>, ReleaseError> {
    let mut out = BTreeMap::new();
    for line in text.lines().filter(|l| !l.trim().is_empty()) {
        let fields: Vec<&str> = line.split_whitespace().collect();
        match fields.as_slice() {
            [bin, ver] if is_plain(bin) && is_version(ver) => {
                out.insert(bin.to_string(), ver.to_string());
            }
            _ => {
                return Err(ReleaseError::BadMetadata(format!(
                    "{VERSIONS_ASSET}: unreadable line \"{line}\""
                )))
            }
        }
    }
    Ok(out)
}

fn read_regular(path: &Path, what: &str) -> Result<Vec<u8>, ReleaseError> {
    let meta = fs::symlink_metadata(path).map_err(|_| ReleaseError::Missing(what.to_string()))?;
    if !meta.is_file() {
        return Err(ReleaseError::Missing(what.to_string()));
    }
    fs::read(path).map_err(|e| ReleaseError::Io(format!("{what}: {e}")))
}

fn check_digest(path: &Path, asset: &str, expected: &str) -> Result<(), ReleaseError> {
    let meta = fs::symlink_metadata(path).map_err(|_| ReleaseError::Missing(asset.to_string()))?;
    if !meta.is_file() || meta.len() == 0 {
        return Err(ReleaseError::Missing(asset.to_string()));
    }
    let actual =
        sha256::hex_of_file(path).map_err(|e| ReleaseError::Io(format!("{asset}: {e}")))?;
    if actual == expected {
        Ok(())
    } else {
        Err(ReleaseError::Mismatch {
            asset: asset.to_string(),
            expected: expected.to_string(),
            actual,
        })
    }
}

pub struct Release {
    pub tag: String,
    sums: BTreeMap<String, String>,
    versions: BTreeMap<String, String>,
    work: WorkDir,
}

impl Release {
    pub fn latest(
        runner: &dyn Runner,
        paths: &Paths,
        arch: &str,
        log: &mut dyn FnMut(&str),
    ) -> Result<Release, ReleaseError> {
        if arch != ARCH {
            return Err(ReleaseError::UnsupportedArch(arch.to_string()));
        }
        let (code, _) = run(runner, &gh(&["auth", "status"]), &mut |_| {})?;
        if code != 0 {
            return Err(ReleaseError::NotAuthenticated);
        }
        let (code, lines) = run(
            runner,
            &gh(&[
                "release", "view", "--repo", REPO_SLUG, "--json", "tagName", "--jq", ".tagName",
            ]),
            &mut |_| {},
        )?;
        if code != 0 {
            let reason = last_line(&lines);
            return Err(if reason.to_ascii_lowercase().contains("not found") {
                ReleaseError::NoRelease
            } else {
                ReleaseError::Gh(reason)
            });
        }
        // Only a line that is a valid tag counts: any noise from
        // `gh` on the error output is ignored.
        let tag = match lines.iter().map(|l| l.trim()).rfind(|l| is_valid_tag(l)) {
            Some(t) => t.to_string(),
            None => return Err(ReleaseError::BadTag(last_line(&lines))),
        };
        let work = WorkDir::create(&paths.cache())
            .map_err(|e| ReleaseError::Io(format!("working directory: {e}")))?;
        log(&format!("Release {tag}: reading the published sums…\n"));
        download(
            runner,
            &tag,
            work.path(),
            &[SUMS_ASSET, VERSIONS_ASSET],
            log,
        )?;
        let sums = parse_sums(&String::from_utf8_lossy(&read_regular(
            &work.path().join(SUMS_ASSET),
            SUMS_ASSET,
        )?))?;
        // VERSIONS is covered by SHA256SUMS: nothing unverifiable is read.
        let expected = sums
            .get(VERSIONS_ASSET)
            .ok_or_else(|| ReleaseError::Missing(VERSIONS_ASSET.to_string()))?;
        check_digest(&work.path().join(VERSIONS_ASSET), VERSIONS_ASSET, expected)?;
        let versions = parse_versions(&String::from_utf8_lossy(&read_regular(
            &work.path().join(VERSIONS_ASSET),
            VERSIONS_ASSET,
        )?))?;
        Ok(Release {
            tag,
            sums,
            versions,
            work,
        })
    }

    pub fn version_of(&self, bin: &str) -> Option<&str> {
        self.versions.get(bin).map(String::as_str)
    }

    pub fn publishes(&self, bin: &str) -> bool {
        self.sums.contains_key(&asset_name(bin))
    }

    pub fn fetch(
        &self,
        runner: &dyn Runner,
        bins: &[String],
        log: &mut dyn FnMut(&str),
    ) -> Result<PathBuf, ReleaseError> {
        let mut wanted: Vec<(String, String, String)> = Vec::new();
        for bin in bins {
            if wanted.iter().any(|(b, _, _)| b == bin) {
                continue;
            }
            let asset = asset_name(bin);
            if !is_plain(bin) || !is_plain(&asset) {
                return Err(ReleaseError::BadMetadata(format!(
                    "invalid binary name: {bin}"
                )));
            }
            let sum = self
                .sums
                .get(&asset)
                .ok_or_else(|| ReleaseError::Missing(asset.clone()))?;
            wanted.push((bin.clone(), asset, sum.clone()));
        }
        let dir = self.work.path().join("bin");
        if wanted.is_empty() {
            return Ok(dir);
        }
        let assets: Vec<&str> = wanted.iter().map(|(_, a, _)| a.as_str()).collect();
        log(&format!(
            "Downloading {} binary(ies) from release {}…\n",
            assets.len(),
            self.tag
        ));
        download(runner, &self.tag, self.work.path(), &assets, log)?;
        for (_, asset, sum) in &wanted {
            check_digest(&self.work.path().join(asset), asset, sum)?;
            log(&format!("SHA-256 verified: {asset}\n"));
        }
        fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(&dir)
            .map_err(|e| ReleaseError::Io(e.to_string()))?;
        for (bin, asset, _) in &wanted {
            let from = self.work.path().join(asset);
            let to = dir.join(bin);
            fs::set_permissions(&from, fs::Permissions::from_mode(0o755))
                .and_then(|()| fs::rename(&from, &to))
                .map_err(|e| ReleaseError::Io(format!("{asset}: {e}")))?;
        }
        Ok(dir)
    }
}

fn download(
    runner: &dyn Runner,
    tag: &str,
    dir: &Path,
    assets: &[&str],
    log: &mut dyn FnMut(&str),
) -> Result<(), ReleaseError> {
    debug_assert!(is_valid_tag(tag) && assets.iter().all(|a| is_plain(a)));
    let dir = dir.display().to_string();
    let mut args = vec!["release", "download", "--repo", REPO_SLUG, "--dir", &dir];
    for a in assets {
        args.push("--pattern");
        args.push(a);
    }
    args.push("--");
    args.push(tag);
    let (code, lines) = run(runner, &gh(&args), log)?;
    if code == 0 {
        Ok(())
    } else {
        Err(ReleaseError::Gh(last_line(&lines)))
    }
}

pub struct ReleaseSource<'a> {
    pub release: &'a Release,
    pub bin_dir: Option<&'a Path>,
}

impl<'a> ReleaseSource<'a> {
    pub fn metadata(release: &'a Release) -> ReleaseSource<'a> {
        ReleaseSource {
            release,
            bin_dir: None,
        }
    }

    pub fn verified(release: &'a Release, bin_dir: &'a Path) -> ReleaseSource<'a> {
        ReleaseSource {
            release,
            bin_dir: Some(bin_dir),
        }
    }
}

impl BinarySource for ReleaseSource<'_> {
    fn locate(&self, _: &RustPort, _: &str) -> Option<PathBuf> {
        None
    }

    fn verified(&self, port: &RustPort) -> Option<PathBuf> {
        let p = self.bin_dir?.join(&port.bin);
        fs::metadata(&p)
            .is_ok_and(|m| m.is_file() && m.permissions().mode() & 0o111 != 0)
            .then_some(p)
    }

    fn release(&self, port: &RustPort) -> Option<ReleaseInfo> {
        port.all_bins()
            .all(|b| self.release.publishes(b))
            .then(|| ReleaseInfo {
                tag: self.release.tag.clone(),
                version: self.release.version_of(&port.bin).map(str::to_string),
            })
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub tag: String,
    pub version: Option<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_are_strict() {
        for ok in ["v0.0.1", "v2.0.0", "v10.20.30"] {
            assert!(is_valid_tag(ok), "{ok}");
        }
        for bad in [
            "",
            "2.0.0",
            "v2",
            "v2.0",
            "v2.0.0.1",
            "v2.0.0-rc1",
            "v2.0.x",
            "v-1.0.0",
            "v2.0.0 ",
            "--repo",
            "v2.0.0;id",
            "vv2.0.0",
            "v1234567890.0.0",
        ] {
            assert!(!is_valid_tag(bad), "{bad:?}");
        }
    }

    #[test]
    fn sums_parsing() {
        let h = "a".repeat(64);
        let m = parse_sums(&format!("{h}  x-x86_64\n{h} *y\n\n")).unwrap();
        assert_eq!(m.len(), 2);
        assert!(parse_sums("").is_err());
        assert!(parse_sums(&format!("{h} x\n")).is_err(), "a single space");
        assert!(parse_sums(&format!("{h}  ../x\n")).is_err());
        assert!(parse_sums(&format!("{h}  -x\n")).is_err());
        assert!(parse_sums("abc  x\n").is_err());
        assert!(parse_sums(&format!("{h}  x\n{h}  x\n")).is_err(), "doublon");
    }

    #[test]
    fn versions_parsing() {
        let m = parse_versions("cosmic-a 1.2.3\ncosmic-b 0.1.0-rc1\n").unwrap();
        assert_eq!(m["cosmic-a"], "1.2.3");
        assert!(parse_versions("a\n").is_err());
        assert!(parse_versions("a 1 2\n").is_err());
        assert!(parse_versions("../a 1\n").is_err());
        assert!(parse_versions("a 1;id\n").is_err());
    }

    #[test]
    fn work_dir_is_private_and_removed() {
        let tmp = tempfile::tempdir().unwrap();
        let path;
        {
            let w = WorkDir::create(&tmp.path().join("c")).unwrap();
            path = w.path().to_path_buf();
            let mode = fs::metadata(&path).unwrap().permissions().mode() & 0o777;
            assert_eq!(mode, 0o700);
            fs::write(path.join("x"), "x").unwrap();
        }
        assert!(!path.exists());
    }

    struct Missing;
    impl Runner for Missing {
        fn run(&self, _: &Cmd, _: &mut dyn FnMut(&str)) -> io::Result<i32> {
            Err(io::Error::from(io::ErrorKind::NotFound))
        }
    }

    #[test]
    fn missing_gh_and_foreign_arch_are_explicit() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::new(tmp.path());
        let e = Release::latest(&Missing, &paths, ARCH, &mut |_| {}).err();
        assert_eq!(e, Some(ReleaseError::GhMissing));
        assert!(e.unwrap().to_string().contains("sudo apt install gh"));
        let e = Release::latest(&Missing, &paths, "aarch64", &mut |_| {}).err();
        assert_eq!(e, Some(ReleaseError::UnsupportedArch("aarch64".into())));
        assert!(!paths.cache().exists(), "nothing is created before acting");
    }
}
