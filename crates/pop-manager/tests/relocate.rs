//! `cosmic-pop-manager relocate` and the new `~/pop-tools` layout, in a
//! temporary HOME: fake machine "installed before ~/pop-tools" (7+ folders
//! `~/.local/share/*-rs`, `.desktop` with absolute `Exec`, units, shortcut RON,
//! `~/.local/bin` links, clone and backups under `~/.local/share/pop-manager/`),
//! fake `systemctl` (never the real session).

mod support;

use pop_manager::footprint::{Proc, ProcTable};
use pop_manager::paths::Paths;
use pop_manager::relocate::{detect, Relocator};
use pop_manager::testing::RecordingInit;
use std::fs;
use std::path::Path;
use support::{cli_run, write_exec, Fixture};

fn read(p: impl AsRef<Path>) -> String {
    fs::read_to_string(p).unwrap()
}

fn relocator<'a>(f: &'a Fixture, init: &'a RecordingInit, force_copy: bool) -> Relocator<'a> {
    Relocator {
        paths: &f.paths,
        init,
        manifest: &f.manifest,
        force_copy,
    }
}

struct Procs(Vec<Proc>);
impl ProcTable for Procs {
    fn all(&self) -> Vec<Proc> {
        self.0.clone()
    }
    fn alive(&self, _: u32) -> bool {
        true
    }
    fn protected(&self) -> Vec<u32> {
        Vec::new()
    }
}

/// Runs a crate's `dist/install.sh` in the bench, with the chosen `POP_TOOLS_HOME`.
fn run_installer(f: &Fixture, crate_dir: &str, tools_home: &Path, args: &[&str]) -> (bool, String) {
    let fake = f.tmp.path().join("fake-bin");
    write_exec(&fake, "#!/bin/sh\necho 'fake 1.0.0'\n");
    let out = std::process::Command::new("bash")
        .arg(f.repo.join(crate_dir).join("dist/install.sh"))
        .args(args)
        .env_clear()
        .env("HOME", &f.home)
        .env("POP_TOOLS_HOME", tools_home)
        .env("PATH", format!("{}:/usr/bin:/bin", f.shim.display()))
        .env("MAINTENANCE_BIN", &fake)
        .env("ORGANIZER_BIN", &fake)
        .env("UPDATECENTER_BIN", &fake)
        .output()
        .unwrap();
    (
        out.status.success(),
        format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
    )
}

#[test]
fn fresh_install_goes_to_pop_tools_apps_and_nowhere_else() {
    let f = Fixture::new(false);
    let base = f.home.join("pop-tools");
    let (ok, log) = run_installer(&f, "crates/maintenance", &base, &[]);
    assert!(ok, "{log}");
    assert!(base.join("apps/maintenance/cosmic-maintenance").is_file());
    assert!(!read(base.join("apps/maintenance/VERSION"))
        .trim()
        .is_empty());
    let desktop = read(f.desktop("com.github.cosmicmaintenance.rs.desktop"));
    assert!(
        desktop.contains(&format!(
            "Exec={}",
            base.join("apps/maintenance/cosmic-maintenance").display()
        )),
        "{desktop}"
    );
    assert!(
        !f.share("cosmic-maintenance-rs").exists(),
        "nothing in the old location"
    );
    let (ok, log) = run_installer(&f, "crates/maintenance", &base, &["uninstall"]);
    assert!(ok, "{log}");
    assert!(!base.join("apps/maintenance").exists());
    assert!(!f
        .desktop("com.github.cosmicmaintenance.rs.desktop")
        .exists());
}

#[test]
fn custom_pop_tools_home_with_spaces_is_quoted_in_launchers() {
    let f = Fixture::new(false);
    let base = f.tmp.path().join("my tools");
    let (ok, log) = run_installer(&f, "crates/update-center", &base, &[]);
    assert!(ok, "{log}");
    let bin = base.join("apps/update-center/cosmic-update-center");
    assert!(bin.is_file());
    let desktop = read(f.desktop("com.github.cosmicupdatecenter.rs.desktop"));
    assert!(
        desktop.contains(&format!("Exec=\"{}\"", bin.display())),
        "{desktop}"
    );
    let unit = read(f.paths.unit_dir().join("cosmic-update-center-rs.service"));
    assert!(
        unit.contains(&format!("ExecStart=\"{}\" check", bin.display())),
        "{unit}"
    );
    assert!(!f.home.join("pop-tools").exists());
    let (ok, log) = run_installer(&f, "crates/update-center", &base, &["uninstall"]);
    assert!(ok, "{log}");
    assert!(!bin.exists());
}

#[test]
fn relative_pop_tools_home_is_refused() {
    let f = Fixture::new(false);
    let (ok, log) = run_installer(&f, "crates/maintenance", Path::new("relative"), &[]);
    assert!(!ok && log.contains("must be an absolute path"), "{log}");
}

#[test]
fn installer_warns_about_an_old_install_and_uninstall_removes_both() {
    let f = Fixture::new(false);
    f.old_layout_world();
    let base = f.home.join("pop-tools");
    let (ok, log) = run_installer(&f, "crates/maintenance", &base, &[]);
    assert!(ok && log.contains("relocate"), "{log}");
    assert!(base.join("apps/maintenance/cosmic-maintenance").is_file());
    assert!(
        f.share("cosmic-maintenance-rs/cosmic-maintenance")
            .is_file(),
        "old folder left behind"
    );
    let (ok, _) = run_installer(&f, "crates/maintenance", &base, &["uninstall"]);
    assert!(ok);
    assert!(!base.join("apps/maintenance/cosmic-maintenance").exists());
    assert!(!f.share("cosmic-maintenance-rs/cosmic-maintenance").exists());
}

#[test]
fn dry_run_changes_nothing() {
    let f = Fixture::new(false);
    f.old_layout_world();
    let before = f.snapshot("");
    let init = RecordingInit::new();
    let r = cli_run(&f, &init, &f.runner(), &["relocate", "--dry-run"]);
    assert_eq!(r.code, 0, "{} {}", r.out, r.err);
    assert!(r.out.contains("cosmic-app-organizer-rs"), "{}", r.out);
    assert_eq!(f.snapshot(""), before);
    assert!(init.calls().is_empty());
}

#[test]
fn refuses_without_yes_when_not_interactive() {
    let f = Fixture::new(false);
    f.old_layout_world();
    let before = f.snapshot("");
    let r = cli_run(&f, &RecordingInit::new(), &f.runner(), &["relocate"]);
    assert_eq!(r.code, 1);
    assert!(r.err.contains("--yes"), "{}", r.err);
    assert_eq!(f.snapshot(""), before);
}

#[test]
fn relocate_moves_everything_and_rewrites_every_path() {
    let f = Fixture::new(false);
    f.old_layout_world();
    let init = RecordingInit::new();
    let r = cli_run(&f, &init, &f.runner(), &["relocate", "--yes"]);
    assert_eq!(r.code, 0, "{} {}", r.out, r.err);

    let base = f.home.join("pop-tools");
    for t in &f.manifest.tools {
        let Some(p) = &t.v2 else { continue };
        let new = base.join("apps").join(&t.key);
        let old = f.paths.legacy_app_dir(&p.install_dir);
        assert!(new.join(&p.bin).is_file(), "{}", t.key);
        assert_eq!(read(new.join("VERSION")).trim(), "1.0.0");
        assert!(
            fs::symlink_metadata(&old).unwrap().file_type().is_symlink(),
            "compatibility link for {}",
            t.key
        );
        assert_eq!(
            fs::canonicalize(&old).unwrap(),
            fs::canonicalize(&new).unwrap()
        );
        let d = read(f.desktop(&format!("{}.desktop", p.desktop_prefix)));
        assert!(
            d.contains(&format!("Exec={}", new.join(&p.bin).display())),
            "{d}"
        );
        assert!(!d.contains(&p.install_dir), "{d}");
        for u in &p.services {
            let unit = read(f.paths.unit_dir().join(u));
            assert!(unit.contains(&new.display().to_string()), "{unit}");
            assert!(!unit.contains(&p.install_dir), "{unit}");
        }
    }
    let launcher = read(base.join("apps/organizer/organizer-launch.sh"));
    assert!(
        launcher.contains(&format!("{}/apps/organizer/", base.display())),
        "{launcher}"
    );
    assert!(!launcher.contains("cosmic-app-organizer-rs"), "{launcher}");
    let ron = read(f.shortcuts_path());
    assert!(ron.contains(&format!(
        "Spawn(\"{}/apps/organizer/organizer-launch.sh\")",
        base.display()
    )));
    assert!(ron.contains(&format!(
        "Spawn(\"{}/apps/organizer/menu-launch.sh\")",
        base.display()
    )));
    assert!(ron.contains("System(WindowSwitcher)"));
    assert_eq!(ron.matches("Super,").count(), 2, "no duplicate");
    assert!(!ron.contains("cosmic-app-organizer-rs"));
    assert!(
        read(f.home.join(".config/autostart/cosmic-widgets.desktop"))
            .contains(&format!("{}/apps/widgets/", base.display()))
    );
    assert_eq!(
        fs::read_link(f.paths.bin_dir().join("session-trim-rs")).unwrap(),
        base.join("apps/session-trim/cosmic-resources")
    );
    assert_eq!(
        fs::read_link(f.paths.bin_dir().join("cosmic-pop-manager")).unwrap(),
        base.join("apps/pop-manager/cosmic-pop-manager")
    );
    assert!(base.join("repo/manifest.json").is_file());
    assert!(fs::symlink_metadata(f.paths.legacy_repo())
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(
        read(base.join("backups/20240101-000000/shortcuts-custom")),
        "{old}"
    );
    assert!(fs::symlink_metadata(f.paths.legacy_backups())
        .unwrap()
        .file_type()
        .is_symlink());
    let made: Vec<_> = fs::read_dir(base.join("backups"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join("files.tsv").is_file())
        .collect();
    assert_eq!(made.len(), 1);
    let index = read(made[0].join("files.tsv"));
    assert!(index.contains("Shortcuts/v1/custom"), "{index}");
    assert!(
        index.contains("com.github.cosmicmaintenance.rs.desktop"),
        "{index}"
    );
    let saved = fs::read_dir(made[0].join("files"))
        .unwrap()
        .flatten()
        .any(|e| read(e.path()).contains("cosmic-app-organizer-rs/organizer-launch.sh"));
    assert!(saved, "the original RON is backed up");
    // Settings intact; systemd: reloaded, never restarted nor enabled.
    assert_eq!(
        read(f.home.join(".config/cosmic-app-organizer/layout.json")),
        "{\"a\":1}"
    );
    assert_eq!(init.calls(), ["daemon-reload"]);
}

#[test]
fn relocate_is_idempotent_and_finish_removes_the_links() {
    let f = Fixture::new(false);
    f.old_layout_world();
    let init = RecordingInit::new();
    assert_eq!(
        cli_run(&f, &init, &f.runner(), &["relocate", "--yes"]).code,
        0
    );
    let after = f.snapshot("");
    let again = cli_run(&f, &init, &f.runner(), &["relocate", "--yes"]);
    assert_eq!(again.code, 0, "{}", again.err);
    assert!(again.out.contains("Nothing to tidy"), "{}", again.out);
    assert_eq!(f.snapshot(""), after, "second pass: nothing moves");

    // A process still using the old path keeps the links.
    let old_bin = f.share("cosmic-app-organizer-rs/cosmic-app-organizer");
    let busy = Procs(vec![Proc {
        pid: 4242,
        argv: vec![old_bin.display().to_string()],
    }]);
    let r = relocator(&f, &init, false).finish(false, &busy);
    assert!(
        !r.ok && r.error.as_deref().unwrap().contains("4242"),
        "{r:?}"
    );
    assert!(fs::symlink_metadata(f.share("cosmic-app-organizer-rs")).is_ok());

    // Nothing uses it anymore: the links go, the data stays.
    let r = relocator(&f, &init, false).finish(true, &Procs(vec![]));
    assert!(r.ok && r.dry_run, "{r:?}");
    assert!(fs::symlink_metadata(f.share("cosmic-app-organizer-rs")).is_ok());
    let r = relocator(&f, &init, false).finish(false, &Procs(vec![]));
    assert!(r.ok, "{r:?}");
    for t in &f.manifest.tools {
        if let Some(p) = &t.v2 {
            assert!(
                fs::symlink_metadata(f.share(&p.install_dir)).is_err(),
                "{}",
                t.key
            );
            assert!(f.app(&format!("{}/{}", t.key, p.bin)).is_file());
        }
    }
    assert!(fs::symlink_metadata(f.paths.legacy_repo()).is_err());
    assert!(f.paths.repo().join("manifest.json").is_file());
    let r = relocator(&f, &init, false).finish(false, &Procs(vec![]));
    assert!(r.ok && r.nothing_to_do);
}

#[test]
fn finish_refuses_while_a_file_still_names_the_old_path() {
    let f = Fixture::new(false);
    f.old_layout_world();
    let init = RecordingInit::new();
    assert_eq!(
        cli_run(&f, &init, &f.runner(), &["relocate", "--yes"]).code,
        0
    );
    fs::write(
        f.desktop("autre.desktop"),
        format!("Exec={}/x\n", f.share("cosmic-maintenance-rs").display()),
    )
    .unwrap();
    let r = relocator(&f, &init, false).finish(false, &Procs(vec![]));
    assert!(
        !r.ok && r.error.as_deref().unwrap().contains("autre.desktop"),
        "{r:?}"
    );
    assert!(fs::symlink_metadata(f.share("cosmic-maintenance-rs")).is_ok());
}

#[test]
fn failed_verification_rolls_everything_back() {
    let f = Fixture::new(false);
    f.old_layout_world();
    // The tablet binary no longer answers --version: verification fails.
    write_exec(
        &f.share("cosmic-tablet-mode-rs/cosmic-tabletd"),
        "#!/bin/sh\nexit 3\n",
    );
    let before = f.snapshot("");
    let init = RecordingInit::new();
    let r = cli_run(&f, &init, &f.runner(), &["relocate", "--yes"]);
    assert_eq!(r.code, 1, "{} {}", r.out, r.err);
    assert!(r.out.contains("Rolled back"), "{}", r.out);
    let after: Vec<String> = f
        .snapshot("")
        .into_iter()
        .filter(|l| !l.contains("pop-tools/backups/") && !l.contains("pop-tools/backups"))
        .collect();
    let before: Vec<String> = before
        .into_iter()
        .filter(|l| !l.contains("pop-tools"))
        .collect();
    let after: Vec<String> = after
        .into_iter()
        .filter(|l| !l.contains("pop-tools"))
        .collect();
    assert_eq!(after, before);
    assert!(f.share("cosmic-app-organizer-rs").is_dir());
    assert!(!fs::symlink_metadata(f.share("cosmic-app-organizer-rs"))
        .unwrap()
        .file_type()
        .is_symlink());
    assert!(!f.app("organizer").exists() && !f.app("tablet-mode").exists());
    assert!(read(f.shortcuts_path()).contains("cosmic-app-organizer-rs/organizer-launch.sh"));
    assert!(fs::read_dir(f.paths.backups())
        .unwrap()
        .flatten()
        .any(|e| e.path().join("files.tsv").is_file()));
}

#[test]
fn conflicting_destination_is_left_alone() {
    let f = Fixture::new(false);
    f.old_layout_world();
    fs::create_dir_all(f.app("maintenance")).unwrap();
    fs::write(f.app("maintenance/other"), "x").unwrap();
    let found = detect(&f.paths, &f.manifest);
    assert!(
        found
            .conflicts
            .iter()
            .any(|c| c.starts_with("maintenance:")),
        "{found:?}"
    );
    assert!(found.moves.iter().all(|m| m.label != "maintenance"));
    let r = cli_run(
        &f,
        &RecordingInit::new(),
        &f.runner(),
        &["relocate", "--yes"],
    );
    assert_eq!(r.code, 0, "{} {}", r.out, r.err);
    assert!(!fs::symlink_metadata(f.share("cosmic-maintenance-rs"))
        .unwrap()
        .file_type()
        .is_symlink());
    assert!(f.app("organizer/cosmic-app-organizer").is_file());
    assert!(read(f.desktop("com.github.cosmicmaintenance.rs.desktop"))
        .contains("cosmic-maintenance-rs"));
}

#[test]
fn copy_across_volumes_is_verified_and_the_old_one_removed_last() {
    let f = Fixture::new(false);
    f.old_layout_world();
    let init = RecordingInit::new();
    let found = detect(&f.paths, &f.manifest);
    let r = relocator(&f, &init, true).apply(&found, false);
    assert!(r.ok, "{r:?}");
    let new = f.app("organizer");
    assert!(new.join("cosmic-app-organizer").is_file());
    let old = f.share("cosmic-app-organizer-rs");
    assert!(fs::symlink_metadata(&old).unwrap().file_type().is_symlink());
    assert_eq!(
        fs::canonicalize(&old).unwrap(),
        fs::canonicalize(&new).unwrap()
    );
    assert!(read(f.desktop("com.github.cosmicapporganizer.rs.desktop"))
        .contains("pop-tools/apps/organizer"));
    assert_eq!(
        read(f.paths.backups().join("20240101-000000/shortcuts-custom")),
        "{old}"
    );
}

#[test]
fn copy_across_volumes_failure_keeps_the_original() {
    let f = Fixture::new(false);
    f.old_layout_world();
    write_exec(
        &f.share("cosmic-maintenance-rs/cosmic-maintenance"),
        "#!/bin/sh\nexit 9\n",
    );
    let before = f.snapshot("pop-tools");
    let init = RecordingInit::new();
    let found = detect(&f.paths, &f.manifest);
    let r = relocator(&f, &init, true).apply(&found, false);
    assert!(!r.ok && r.rolled_back, "{r:?}");
    assert_eq!(f.snapshot("pop-tools"), before);
    assert!(!f.app("organizer").exists());
    assert!(!fs::symlink_metadata(f.share("cosmic-app-organizer-rs"))
        .unwrap()
        .file_type()
        .is_symlink());
}

#[test]
fn custom_tools_home_with_spaces_gets_quoted_exec_lines() {
    let f = Fixture::new(false);
    f.old_layout_world();
    let base = f.tmp.path().join("my tools");
    let paths = Paths::new(&f.home).with_tools_home(&base);
    let init = RecordingInit::new();
    let found = detect(&paths, &f.manifest);
    let r = Relocator {
        paths: &paths,
        init: &init,
        manifest: &f.manifest,
        force_copy: false,
    }
    .apply(&found, false);
    assert!(r.ok, "{r:?}");
    let bin = base.join("apps/maintenance/cosmic-maintenance");
    assert!(bin.is_file());
    let d = read(f.desktop("com.github.cosmicmaintenance.rs.desktop"));
    assert!(d.contains(&format!("Exec=\"{}\"", bin.display())), "{d}");
    let unit = read(f.paths.unit_dir().join("cosmic-update-center-rs.service"));
    assert!(
        unit.contains(&format!(
            "ExecStart=\"{}\" check",
            base.join("apps/update-center/cosmic-update-center")
                .display()
        )),
        "{unit}"
    );
    assert!(base.join("repo/manifest.json").is_file());
}

#[test]
fn update_proposes_the_relocation_and_does_it_with_yes() {
    let f = Fixture::new(false);
    f.old_layout_world();
    let init = RecordingInit::new();
    let r = cli_run(&f, &init, &f.runner(), &["update", "--offline"]);
    assert!(r.out.contains("relocate"), "{}", r.out);
    assert!(!f.app("maintenance").exists());
    let r = cli_run(
        &f,
        &init,
        &f.runner(),
        &["update", "--offline", "--dry-run", "--yes"],
    );
    assert!(!r.out.contains("Ancienne disposition"), "{}", r.out);
    assert!(!f.app("maintenance").exists());
    let r = cli_run(&f, &init, &f.runner(), &["update", "--offline", "--yes"]);
    assert!(
        f.app("maintenance/cosmic-maintenance").is_file(),
        "{} {}",
        r.out,
        r.err
    );
}

#[test]
fn state_sees_the_old_layout_then_the_new_one() {
    let f = Fixture::new(false);
    f.old_layout_world();
    let init = RecordingInit::new();
    let r = cli_run(&f, &init, &f.runner(), &["--json", "status", "maintenance"]);
    assert_eq!(r.code, 0, "{}", r.err);
    let v2 = &r.json()["v2"];
    assert_eq!(v2["installed"], true);
    assert_eq!(v2["legacy_layout"], true);
    assert_eq!(
        cli_run(&f, &init, &f.runner(), &["relocate", "--yes"]).code,
        0
    );
    let r = cli_run(&f, &init, &f.runner(), &["--json", "status", "maintenance"]);
    let v2 = &r.json()["v2"];
    assert_eq!(v2["installed"], true);
    assert_eq!(v2["legacy_layout"], false);
    assert_eq!(v2["path"], f.app("maintenance").display().to_string());
}

#[test]
fn remove_cleans_the_new_dir_and_a_leftover_old_link() {
    let f = Fixture::new(false);
    f.old_layout_world();
    let init = RecordingInit::new();
    assert_eq!(
        cli_run(&f, &init, &f.runner(), &["relocate", "--yes"]).code,
        0
    );
    // The bench installers are the real ones: remove sync (no service).
    let r = cli_run(&f, &init, &f.runner(), &["remove", "maintenance"]);
    assert_eq!(r.code, 0, "{} {}", r.out, r.err);
    assert!(!f.app("maintenance").exists());
    assert!(fs::symlink_metadata(f.share("cosmic-maintenance-rs")).is_err());
}
