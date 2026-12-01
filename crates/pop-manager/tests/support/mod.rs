//! Shared test bench for the integration tests.
//!
//! Everything happens in a temporary folder: a fake `$HOME`, a minimal copy of
//! the repository (the real `manifest.json`, the real `Cargo.toml` and `dist/`
//! of the crates, hence the real `install.sh`) with dummy binaries, and a fake
//! `systemctl` at the head of the installers' `PATH`. The scripts can therefore
//! neither write to the real `$HOME` nor talk to the real session.
#![allow(dead_code)]

use pop_manager::cli::{self, Command, Ctx, Opts};
use pop_manager::init::Init;
use pop_manager::manifest::Manifest;
use pop_manager::paths::Paths;
use pop_manager::runner::{Cmd, ProcessRunner, Runner};
use pop_manager::source::Host;
use pop_manager::testing::NoProcs;
use std::collections::HashMap;
use std::ffi::OsString;
use std::fs;
use std::io;
use std::os::unix::fs::{symlink, PermissionsExt};
use std::path::{Path, PathBuf};

pub fn workspace() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

pub fn copy_dir(from: &Path, to: &Path) {
    fs::create_dir_all(to).unwrap();
    for e in fs::read_dir(from).unwrap().flatten() {
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if e.file_type().unwrap().is_dir() {
            copy_dir(&src, &dst);
        } else {
            fs::copy(&src, &dst).unwrap();
        }
    }
}

pub fn write_exec(path: &Path, body: &str) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

pub struct Fixture {
    pub tmp: tempfile::TempDir,
    pub home: PathBuf,
    pub repo: PathBuf,
    pub shim: PathBuf,
    pub paths: Paths,
    pub manifest: Manifest,
}

impl Fixture {
    /// `binaries`: provides (or not) a dummy binary per port, in
    /// `dist/bin/<arch>/`.
    pub fn new(binaries: bool) -> Fixture {
        let tmp = tempfile::tempdir().unwrap();
        let home = tmp.path().join("home");
        let repo = tmp.path().join("repo");
        let shim = tmp.path().join("shim");
        fs::create_dir_all(&home).unwrap();
        let ws = workspace();
        fs::create_dir_all(&repo).unwrap();
        fs::copy(ws.join("manifest.json"), repo.join("manifest.json")).unwrap();
        let manifest = Manifest::load(&repo.join("manifest.json")).unwrap();
        for t in &manifest.tools {
            if let Some(p) = &t.v2 {
                let dst = repo.join(&p.crate_dir);
                fs::create_dir_all(&dst).unwrap();
                fs::copy(
                    ws.join(&p.crate_dir).join("Cargo.toml"),
                    dst.join("Cargo.toml"),
                )
                .unwrap();
                copy_dir(&ws.join(&p.crate_dir).join("dist"), &dst.join("dist"));
                if binaries {
                    write_exec(
                        &dst.join(format!("dist/bin/{}/{}", std::env::consts::ARCH, p.bin)),
                        &format!("#!/bin/sh\necho '{} (factice)'\n", p.bin),
                    );
                }
            }
            if let Some(l) = &t.v1 {
                write_exec(&repo.join(l.installer_rel()), &fake_v1_installer(l));
                fs::write(
                    repo.join(format!("apps/{}/main.py", l.dir)),
                    "print('v1')\n",
                )
                .unwrap();
            }
        }
        fs::copy(ws.join("install.sh"), repo.join("install.sh")).unwrap();
        write_exec(
            &shim.join("systemctl"),
            "#!/bin/sh\necho \"$*\" >> \"$HOME/systemctl.log\"\ncase \"$2\" in is-enabled|is-active) exit 1;; esac\nexit 0\n",
        );
        let paths = Paths::new(&home);
        FakeGh::install(&shim);
        Fixture {
            tmp,
            home,
            repo,
            shim,
            paths,
            manifest,
        }
    }

    /// Host without `cargo`: only a ready binary makes a port
    /// installable (and nothing can start a build).
    pub fn host(&self) -> Host {
        Host {
            arch: std::env::consts::ARCH.to_string(),
            path: OsString::new(),
            overrides: HashMap::new(),
        }
    }

    pub fn runner(&self) -> ProcessRunner {
        let host_path = std::env::var("PATH").unwrap_or_default();
        ProcessRunner::with_env(vec![
            ("HOME".into(), self.home.display().to_string()),
            (
                "PATH".into(),
                format!("{}:{host_path}", self.shim.display()),
            ),
            (
                "XDG_RUNTIME_DIR".into(),
                self.tmp.path().join("run").display().to_string(),
            ),
            ("XDG_SESSION_TYPE".into(), "tty".into()),
        ])
    }

    pub fn systemctl_log(&self) -> Vec<String> {
        fs::read_to_string(self.home.join("systemctl.log"))
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    pub fn share(&self, name: &str) -> PathBuf {
        self.paths.share().join(name)
    }

    pub fn app(&self, rel: &str) -> PathBuf {
        self.paths.apps().join(rel)
    }

    pub fn desktop(&self, name: &str) -> PathBuf {
        self.paths.applications().join(name)
    }
}

/// Fake v1 installer built from the manifest: same visible side effects as the
/// real ones (folder, launcher, units) without depending on GTK.
fn fake_v1_installer(l: &pop_manager::manifest::Legacy) -> String {
    let mut s = format!(
        "#!/usr/bin/env bash\nset -euo pipefail\nSRC=\"$(cd \"$(dirname \"${{BASH_SOURCE[0]}}\")\" && pwd)\"\n\
         mkdir -p \"$HOME/.local/share/{d}\" \"$HOME/.local/share/applications\" \"$HOME/.config/systemd/user\"\n\
         cp \"$SRC\"/*.py \"$HOME/.local/share/{d}/\"\n\
         echo '[Desktop Entry]' > \"$HOME/.local/share/applications/{p}.desktop\"\n\
         echo '[Desktop Entry]' > \"$HOME/.local/share/applications/{p}.PanelButton.desktop\"\n",
        d = l.install_dir,
        p = l.desktop_prefix
    );
    for u in &l.services {
        s += &format!(
            "echo '[Unit]' > \"$HOME/.config/systemd/user/{u}\"\nsystemctl --user enable --now {u}\n"
        );
    }
    s + "echo 'v1 installed'\n"
}

/// Launcher that always fails (for error cases).
pub struct Failing;
impl Runner for Failing {
    fn run(&self, _: &Cmd, on_line: &mut dyn FnMut(&str)) -> io::Result<i32> {
        on_line("simulated failure");
        Ok(3)
    }
}

pub fn ctx<'a>(f: &Fixture, init: &'a dyn Init, runner: &'a dyn Runner) -> Ctx<'a> {
    Ctx {
        paths: f.paths.clone(),
        host: f.host(),
        init,
        runner,
        source: None,
        procs: &NoProcs,
        releases: false,
        env_repo: None,
        exe: None,
    }
}

pub struct Ran {
    pub code: i32,
    pub out: String,
    pub err: String,
}

impl Ran {
    pub fn json(&self) -> serde_json::Value {
        serde_json::from_str(&self.out)
            .unwrap_or_else(|e| panic!("JSON invalide ({e}) : {}", self.out))
    }
}

pub fn cli_run(f: &Fixture, init: &dyn Init, runner: &dyn Runner, args: &[&str]) -> Ran {
    let args: Vec<String> = args.iter().map(|s| s.to_string()).collect();
    let (mut opts, cmd): (Opts, Command) = cli::parse(&args).expect("arguments valides");
    opts.repo = Some(f.repo.clone());
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = cli::run(&ctx(f, init, runner), &opts, &cmd, &mut out, &mut err);
    Ran {
        code,
        out: String::from_utf8(out).unwrap(),
        err: String::from_utf8(err).unwrap(),
    }
}

impl Fixture {
    /// Minimal PATH folder for the root `install.sh`: essential system
    /// tools (links), fake `systemctl`, fake `python3` (the v1 `gi` test) and,
    /// if requested, a fake `cargo`. Never the real cargo.
    pub fn script_path(&self, with_cargo: bool) -> String {
        let bin = self.tmp.path().join("scriptbin");
        fs::create_dir_all(&bin).unwrap();
        for tool in [
            "bash", "uname", "dirname", "env", "sed", "awk", "cat", "install", "mkdir", "cp", "rm",
            "rmdir", "ln", "head", "tr", "grep", "chmod", "id", "sleep",
        ] {
            let real = ["/usr/bin", "/bin"]
                .iter()
                .map(|d| Path::new(d).join(tool))
                .find(|p| p.exists())
                .unwrap_or_else(|| panic!("{tool} not found"));
            let _ = std::os::unix::fs::symlink(real, bin.join(tool));
        }
        write_exec(&bin.join("python3"), "#!/bin/sh\nexit 0\n");
        if with_cargo {
            write_exec(
                &bin.join("cargo"),
                "#!/bin/sh\necho 'fake cargo: must not build' >&2\nexit 1\n",
            );
        }
        format!("{}:{}", self.shim.display(), bin.display())
    }
}

/// Fake `gh` placed in the bench `PATH`: serves local assets, logs its
/// arguments, rejects any option it does not know (hence the exact shape of the
/// emitted commands). Default: authenticated, no release published.
pub struct FakeGh {
    dir: PathBuf,
}

const FAKE_GH: &str = r#"#!/bin/bash
D="@DIR@"
echo "$*" >> "$D/log"
case "$1 $2" in
  "auth status")
    if [ -f "$D/noauth" ]; then echo "You are not logged into any GitHub hosts." >&2; exit 1; fi
    exit 0 ;;
  "release view")
    if [ -f "$D/netdown" ]; then echo "error connecting to api.github.com" >&2; exit 1; fi
    if [ ! -f "$D/tag" ]; then echo "release not found" >&2; exit 1; fi
    cat "$D/tag"; exit 0 ;;
  "release download")
    shift 2; dir=""; pats=(); tag=""
    while [ $# -gt 0 ]; do
      case "$1" in
        --repo) shift 2 ;;
        --dir) dir="$2"; shift 2 ;;
        --pattern) pats+=("$2"); shift 2 ;;
        --) tag="$2"; shift 2; [ $# -eq 0 ] || { echo "arguments en trop" >&2; exit 2; } ;;
        *) echo "option inconnue : $1" >&2; exit 2 ;;
      esac
    done
    if [ -f "$D/netdown" ]; then echo "error connecting to api.github.com" >&2; exit 1; fi
    [ "$tag" = "$(cat "$D/tag")" ] || { echo "release not found" >&2; exit 1; }
    for p in "${pats[@]}"; do
      [ -f "$D/assets/$p" ] || { echo "no assets match the file pattern" >&2; exit 1; }
      cp "$D/assets/$p" "$dir/$p"
    done
    exit 0 ;;
esac
echo "gh factice : commande inattendue : $*" >&2
exit 2
"#;

impl FakeGh {
    pub fn install(shim: &Path) -> FakeGh {
        let dir = shim.join("ghdata");
        fs::create_dir_all(dir.join("assets")).unwrap();
        write_exec(
            &shim.join("gh"),
            &FAKE_GH.replace("@DIR@", &dir.display().to_string()),
        );
        FakeGh { dir }
    }

    pub fn of(f: &Fixture) -> FakeGh {
        FakeGh {
            dir: f.shim.join("ghdata"),
        }
    }

    fn asset(&self, name: &str) -> PathBuf {
        self.dir.join("assets").join(name)
    }

    /// Publishes a release `tag`: a dummy binary (answering `--version`)
    /// per manifest binary, `VERSIONS` and `SHA256SUMS` (real `sha256sum`).
    pub fn publish(&self, f: &Fixture, tag: &str, version: &str) {
        fs::write(self.dir.join("tag"), format!("{tag}\n")).unwrap();
        let mut versions = String::new();
        for p in f.manifest.tools.iter().filter_map(|t| t.v2.as_ref()) {
            for b in p.all_bins() {
                write_exec(
                    &self.asset(&format!("{b}-x86_64")),
                    &format!(
                        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo '{b} {version}'; exit 0; fi\necho '{b} (release {version})'\n"
                    ),
                );
                versions += &format!("{b} {version}\n");
            }
        }
        fs::write(self.asset("VERSIONS"), versions).unwrap();
        self.resum();
    }

    pub fn resum(&self) {
        let _ = fs::remove_file(self.asset("SHA256SUMS"));
        let out = std::process::Command::new("sh")
            .current_dir(self.dir.join("assets"))
            .args([
                "-c",
                "sha256sum -- * > ../SHA256SUMS && mv ../SHA256SUMS SHA256SUMS",
            ])
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }

    pub fn corrupt(&self, asset: &str) {
        fs::write(self.asset(asset), "#!/bin/sh\necho trapped\n").unwrap();
    }

    pub fn forget_sum(&self, asset: &str) {
        let sums = fs::read_to_string(self.asset("SHA256SUMS")).unwrap();
        let kept: String = sums
            .lines()
            .filter(|l| !l.ends_with(&format!("  {asset}")))
            .map(|l| format!("{l}\n"))
            .collect();
        fs::write(self.asset("SHA256SUMS"), kept).unwrap();
    }

    pub fn remove_asset(&self, asset: &str) {
        fs::remove_file(self.asset(asset)).unwrap();
    }

    pub fn set_asset(&self, bin: &str, script: &str) {
        write_exec(&self.asset(&format!("{bin}-x86_64")), script);
        self.resum();
    }

    pub fn set_tag(&self, tag: &str) {
        fs::write(self.dir.join("tag"), format!("{tag}\n")).unwrap();
    }

    pub fn unauthenticated(&self) {
        fs::write(self.dir.join("noauth"), "").unwrap();
    }

    pub fn network_down(&self) {
        fs::write(self.dir.join("netdown"), "").unwrap();
    }

    pub fn calls(&self) -> Vec<String> {
        fs::read_to_string(self.dir.join("log"))
            .unwrap_or_default()
            .lines()
            .map(str::to_string)
            .collect()
    }

    pub fn downloads(&self) -> Vec<String> {
        self.calls()
            .into_iter()
            .filter(|c| c.starts_with("release download"))
            .collect()
    }
}

const STATEFUL_SYSTEMCTL: &str = r#"#!/bin/sh
S="$HOME/.sysd"; mkdir -p "$S"
echo "$*" >> "$HOME/systemctl.log"
shift
case "$1" in
  enable) touch "$S/e.$3" "$S/a.$3" ;;
  disable) rm -f "$S/e.$3" "$S/a.$3" ;;
  is-enabled) [ -f "$S/e.$3" ] ;;
  is-active) [ -f "$S/a.$3" ] ;;
  *) exit 0 ;;
esac
"#;

/// Super -> v1 organizer, Super+Space -> old menu, one foreign entry.
pub fn v1_shortcuts(home: &Path) -> String {
    let h = home.display();
    format!(
        "{{\n    (\n        modifiers: [\n            Super,\n        ],\n    ): Spawn(\"{h}/.local/share/cosmic-app-organizer/organizer-launch.sh\"),\n    (\n        modifiers: [\n            Super,\n        ],\n        key: \"space\",\n    ): Spawn(\"{h}/.local/share/cosmic-app-menu/app-menu-launch.sh\"),\n    (\n        modifiers: [\n            Alt,\n        ],\n        key: \"Tab\",\n    ): System(WindowSwitcher),\n}}\n"
    )
}

pub const V1_WINGS: &str = "(\n    wings: Some(([\n        \"CosmicPanelWorkspacesButton\",\n        \"CosmicPanelAppButton\",\n        \"com.github.cosmicapporganizer.PanelButton\",\n        \"com.github.cosmictabletmode.PanelButton\",\n        \"com.github.cosmicupdatecenter.PanelButton\",\n    ], [\n        \"Tray\",\n    ])),\n)\n";

/// Script of a fake v2 binary: answers `--version` and knows `panel add`.
pub fn fake_tool_script(bin: &str, version: &str, panel_id: Option<&str>) -> String {
    let panel = match panel_id {
        Some(id) => format!(
            "if [ \"$1 $2\" = \"panel add\" ]; then PW=\"$HOME/.config/cosmic/com.system76.CosmicPanel.Panel/v1/plugins_wings\"; grep -q '{id}' \"$PW\" || sed -i 's#^\\( *\\)\"CosmicPanelAppButton\",#&\\n\\1\"{id}\",#' \"$PW\"; exit 0; fi\n"
        ),
        None => String::new(),
    };
    format!(
        "#!/bin/sh\nif [ \"$1\" = \"--version\" ]; then echo '{bin} {version}'; exit 0; fi\n{panel}exit 0\n"
    )
}

/// Fake organizer that really edits the shortcut and panel files, like the
/// real one's `shortcut` and `panel` subcommands.
pub fn fake_organizer_script(version: &str, edit_shortcuts: bool) -> String {
    let (add, menu) = if edit_shortcuts {
        (
            "sed -i \"s#$H/.local/share/cosmic-app-organizer/organizer-launch.sh#$H/pop-tools/apps/organizer/organizer-launch.sh#\" \"$SC\"",
            "sed -i \"s#$H/.local/share/cosmic-app-menu/app-menu-launch.sh#$H/pop-tools/apps/organizer/menu-launch.sh#\" \"$SC\"",
        )
    } else {
        (":", ":")
    };
    format!(
        "#!/bin/bash\nH=\"$HOME\"\nSC=\"$H/.config/cosmic/com.system76.CosmicSettings.Shortcuts/v1/custom\"\nPW=\"$H/.config/cosmic/com.system76.CosmicPanel.Panel/v1/plugins_wings\"\necho \"$*\" >> \"$H/organizer.log\"\ncase \"$1 $2\" in\n  '--version '*) echo 'cosmic-app-organizer {version}' ;;\n  'shortcut add') {add} ;;\n  'shortcut menu-add') {menu} ;;\n  'panel add') grep -q 'cosmicapporganizer.rs.PanelButton' \"$PW\" || sed -i 's#^\\( *\\)\"CosmicPanelAppButton\",#&\\n\\1\"com.github.cosmicapporganizer.rs.PanelButton\",#' \"$PW\" ;;\nesac\nexit 0\n"
    )
}

impl Fixture {
    /// Stateful `systemctl` (files under `$HOME/.sysd`) instead of the silent fake.
    pub fn stateful_systemctl(&self) {
        write_exec(&self.shim.join("systemctl"), STATEFUL_SYSTEMCTL);
    }

    pub fn unit_enabled(&self, unit: &str) -> bool {
        self.home.join(format!(".sysd/e.{unit}")).exists()
    }

    pub fn unit_active(&self, unit: &str) -> bool {
        self.home.join(format!(".sysd/a.{unit}")).exists()
    }

    fn set_unit(&self, unit: &str) {
        fs::create_dir_all(self.home.join(".sysd")).unwrap();
        fs::write(self.home.join(format!(".sysd/e.{unit}")), "").unwrap();
        fs::write(self.home.join(format!(".sysd/a.{unit}")), "").unwrap();
    }

    pub fn shortcuts_path(&self) -> PathBuf {
        self.paths.shortcuts_file()
    }

    pub fn wings_path(&self) -> PathBuf {
        self.paths.panel_file()
    }

    /// The v1 of all tools, installed: folders, launchers, (active) units,
    /// shortcuts, panel buttons, settings. The v1 manager's clone
    /// (`pop-manager/repo`) and its backups share the pop-manager v1 folder.
    pub fn v1_world(&self) {
        self.stateful_systemctl();
        let share = self.paths.share();
        let apps = self.paths.applications();
        fs::create_dir_all(&apps).unwrap();
        fs::create_dir_all(self.paths.unit_dir()).unwrap();
        for t in &self.manifest.tools {
            let Some(l) = &t.v1 else { continue };
            let d = share.join(&l.install_dir);
            fs::create_dir_all(&d).unwrap();
            fs::write(d.join("main.py"), "print('v1')\n").unwrap();
            fs::write(d.join("organizer-launch.sh"), "#!/bin/sh\n").unwrap();
            fs::write(
                apps.join(format!("{}.desktop", l.desktop_prefix)),
                "[Desktop Entry]\n",
            )
            .unwrap();
            for u in &l.services {
                fs::write(self.paths.unit_dir().join(u), "[Unit]\n").unwrap();
                self.set_unit(u);
            }
        }
        for ext in ["PanelButton.desktop", "Applet.desktop"] {
            fs::write(
                apps.join(format!("com.github.cosmicapporganizer.{ext}")),
                "",
            )
            .unwrap();
        }
        for p in ["cosmictabletmode", "cosmicupdatecenter"] {
            fs::write(apps.join(format!("com.github.{p}.PanelButton.desktop")), "").unwrap();
        }
        let pm = share.join("pop-manager");
        fs::create_dir_all(pm.join("repo/.git")).unwrap();
        fs::create_dir_all(pm.join("backups/anciennes")).unwrap();
        fs::write(pm.join("manager.py"), "").unwrap();
        fs::write(pm.join("manifest.json"), "{}").unwrap();
        for (d, f) in [
            ("cosmic-tablet-mode", "config.json"),
            ("cosmic-app-organizer", "layout.json"),
        ] {
            let c = self.home.join(".config").join(d);
            fs::create_dir_all(&c).unwrap();
            fs::write(c.join(f), "{\"a\":1}").unwrap();
        }
        fs::create_dir_all(self.shortcuts_path().parent().unwrap()).unwrap();
        fs::write(self.shortcuts_path(), v1_shortcuts(&self.home)).unwrap();
        fs::create_dir_all(self.wings_path().parent().unwrap()).unwrap();
        fs::write(self.wings_path(), V1_WINGS).unwrap();
    }

    pub fn publish_release(&self, gh: &FakeGh) {
        gh.publish(self, "v2.0.0", "9.9.9");
        gh.set_asset(
            "cosmic-app-organizer",
            &fake_organizer_script("9.9.9", true),
        );
        gh.set_asset(
            "cosmic-tablet-settings",
            &fake_tool_script(
                "cosmic-tablet-settings",
                "9.9.9",
                Some("com.github.cosmictabletmode.rs.PanelButton"),
            ),
        );
        gh.set_asset(
            "cosmic-update-center",
            &fake_tool_script(
                "cosmic-update-center",
                "9.9.9",
                Some("com.github.cosmicupdatecenter.rs.PanelButton"),
            ),
        );
    }

    pub fn run_bin(&self, args: &[&str]) -> std::process::Output {
        std::process::Command::new(env!("CARGO_BIN_EXE_cosmic-pop-manager"))
            .env_clear()
            .env("HOME", &self.home)
            .env("PATH", format!("{}:/usr/bin:/bin", self.shim.display()))
            .env("XDG_RUNTIME_DIR", self.tmp.path().join("run"))
            .arg("--repo")
            .arg(&self.repo)
            .args(args)
            .output()
            .unwrap()
    }

    /// Fingerprint of the HOME tree (paths and contents), excluding bench logs.
    pub fn tree_digest(&self) -> String {
        fn walk(dir: &Path, out: &mut Vec<String>, root: &Path) {
            let mut entries: Vec<_> = fs::read_dir(dir).unwrap().flatten().collect();
            entries.sort_by_key(|e| e.file_name());
            for e in entries {
                let p = e.path();
                let rel = p.strip_prefix(root).unwrap().display().to_string();
                if rel.ends_with(".log") || rel.starts_with(".sysd") || rel.starts_with(".cache") {
                    continue;
                }
                if p.is_dir() {
                    out.push(format!("D {rel}"));
                    walk(&p, out, root);
                } else {
                    out.push(format!(
                        "F {rel} {}",
                        fs::read_to_string(&p).unwrap_or_default().len()
                    ));
                    out.push(fs::read_to_string(&p).unwrap_or_default());
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.home, &mut out, &self.home);
        out.join("\n")
    }
}

/// Super -> Rust launcher of the old location, Super+Space -> its menu.
pub fn old_rs_shortcuts(home: &Path) -> String {
    let h = home.display();
    format!(
        "{{\n    (\n        modifiers: [\n            Super,\n        ],\n    ): Spawn(\"{h}/.local/share/cosmic-app-organizer-rs/organizer-launch.sh\"),\n    (\n        modifiers: [\n            Super,\n        ],\n        key: \"space\",\n    ): Spawn(\"{h}/.local/share/cosmic-app-organizer-rs/menu-launch.sh\"),\n    (\n        modifiers: [\n            Alt,\n        ],\n        key: \"Tab\",\n    ): System(WindowSwitcher),\n}}\n"
    )
}

impl Fixture {
    /// The v2 of all tools as the old `install.sh` laid it out:
    /// `~/.local/share/<name>-rs`, `.desktop` and units with absolute paths,
    /// shortcut RON, `~/.local/bin` links, clone and backups under
    /// `~/.local/share/pop-manager/`.
    pub fn old_layout_world(&self) {
        let apps = self.paths.applications();
        fs::create_dir_all(&apps).unwrap();
        fs::create_dir_all(self.paths.unit_dir()).unwrap();
        fs::create_dir_all(self.paths.bin_dir()).unwrap();
        for t in &self.manifest.tools {
            let Some(p) = &t.v2 else { continue };
            let d = self.paths.legacy_app_dir(&p.install_dir);
            fs::create_dir_all(&d).unwrap();
            for bin in std::iter::once(&p.bin).chain(&p.extra_bins) {
                write_exec(&d.join(bin), &fake_tool_script(bin, "1.0.0", None));
            }
            fs::write(d.join("VERSION"), "1.0.0\n").unwrap();
            if t.key == "organizer" {
                for sh in ["organizer-launch.sh", "menu-launch.sh"] {
                    write_exec(
                        &d.join(sh),
                        &format!(
                            "#!/usr/bin/env bash\nBIN=\"$HOME/.local/share/{}/{}\"\nexec \"$BIN\" \"$@\"\n",
                            p.install_dir, p.bin
                        ),
                    );
                }
            }
            fs::write(
                apps.join(format!("{}.desktop", p.desktop_prefix)),
                format!(
                    "[Desktop Entry]\nName=x\nExec={}\nType=Application\n",
                    d.join(&p.bin).display()
                ),
            )
            .unwrap();
            fs::write(
                apps.join(format!("{}.PanelButton.desktop", p.desktop_prefix)),
                "[Desktop Entry]\nExec=cosmic-panel-button x\n",
            )
            .unwrap();
            for u in &p.services {
                let exec = d.join(&p.bin).display().to_string();
                fs::write(
                    self.paths.unit_dir().join(u),
                    format!("[Unit]\nDescription=x\n\n[Service]\nExecStart={exec} check\n"),
                )
                .unwrap();
            }
            match t.key.as_str() {
                "session-trim" => {
                    symlink(d.join(&p.bin), self.paths.bin_dir().join("session-trim-rs")).unwrap()
                }
                "pop-manager" => symlink(
                    d.join("cosmic-pop-manager"),
                    self.paths.bin_dir().join("cosmic-pop-manager"),
                )
                .unwrap(),
                "widgets" => {
                    let a = self.home.join(".config/autostart");
                    fs::create_dir_all(&a).unwrap();
                    fs::write(
                        a.join("cosmic-widgets.desktop"),
                        format!("[Desktop Entry]\nExec={}\n", d.join(&p.bin).display()),
                    )
                    .unwrap();
                }
                _ => {}
            }
        }
        let c = self.home.join(".config/cosmic-app-organizer");
        fs::create_dir_all(&c).unwrap();
        fs::write(c.join("layout.json"), "{\"a\":1}").unwrap();
        fs::create_dir_all(self.shortcuts_path().parent().unwrap()).unwrap();
        fs::write(self.shortcuts_path(), old_rs_shortcuts(&self.home)).unwrap();
        fs::create_dir_all(self.wings_path().parent().unwrap()).unwrap();
        fs::write(self.wings_path(), V1_WINGS).unwrap();
        let old_repo = self.paths.legacy_repo();
        copy_dir(&self.repo, &old_repo);
        fs::create_dir_all(old_repo.join(".git")).unwrap();
        fs::write(old_repo.join(".git/HEAD"), "ref: refs/heads/main\n").unwrap();
        let b = self.paths.legacy_backups().join("20240101-000000");
        fs::create_dir_all(&b).unwrap();
        fs::write(b.join("shortcuts-custom"), "{old}").unwrap();
    }

    /// Paths, types and contents of the whole HOME (links followed as links),
    /// without `exclude` (relative to HOME).
    pub fn snapshot(&self, exclude: &str) -> Vec<String> {
        fn walk(dir: &Path, root: &Path, exclude: &str, out: &mut Vec<String>) {
            let mut entries: Vec<_> = fs::read_dir(dir).unwrap().flatten().collect();
            entries.sort_by_key(|e| e.file_name());
            for e in entries {
                let p = e.path();
                let rel = p.strip_prefix(root).unwrap().display().to_string();
                if rel == exclude || rel.ends_with(".log") || rel.starts_with(".sysd") {
                    continue;
                }
                let ft = e.file_type().unwrap();
                if ft.is_symlink() {
                    out.push(format!(
                        "L {rel} -> {}",
                        fs::read_link(&p).unwrap().display()
                    ));
                } else if ft.is_dir() {
                    out.push(format!("D {rel}"));
                    walk(&p, root, exclude, out);
                } else {
                    out.push(format!(
                        "F {rel} {}",
                        fs::read_to_string(&p).unwrap_or_default()
                    ));
                }
            }
        }
        let mut out = Vec::new();
        walk(&self.home, &self.home, exclude, &mut out);
        out
    }
}
