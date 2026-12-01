//! install / update / remove / switch with the real `dist/install.sh` of the
//! crates, in a temporary HOME. `systemctl` is a fake (at the head of the
//! installers' PATH, and `RecordingInit` for the manager's own actions).

mod support;

use pop_manager::testing::{RecordingInit, RecordingRunner};
use std::fs;
use support::{cli_run, ctx, Failing, Fixture};

fn names(dir: &std::path::Path) -> Vec<String> {
    let mut v: Vec<String> = fs::read_dir(dir)
        .map(|d| {
            d.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    v.sort();
    v
}

fn set_crate_version(f: &Fixture, crate_dir: &str, version: &str) {
    let p = f.repo.join(crate_dir).join("Cargo.toml");
    let s = fs::read_to_string(&p).unwrap();
    let old = s
        .lines()
        .find(|l| l.starts_with("version = "))
        .unwrap()
        .to_string();
    fs::write(p, s.replace(&old, &format!("version = \"{version}\""))).unwrap();
}

#[test]
fn every_declared_port_installs_and_uninstalls_cleanly() {
    let f = Fixture::new(true);
    let init = RecordingInit::new();
    let runner = f.runner();
    for tool in f.manifest.tools.iter().filter(|t| t.v2.is_some()) {
        let p = tool.v2.as_ref().unwrap();
        let r = cli_run(
            &f,
            &init,
            &runner,
            &["--json", "install", &tool.key, "--v2"],
        );
        assert_eq!(r.code, 0, "{} : {} {}", tool.key, r.out, r.err);

        let dir = f.app(&tool.key);
        assert!(dir.join(&p.bin).is_file(), "{}: binary installed", tool.key);
        let cargo = fs::read_to_string(f.repo.join(&p.crate_dir).join("Cargo.toml")).unwrap();
        assert_eq!(
            fs::read_to_string(dir.join("VERSION")).unwrap().trim(),
            pop_manager::repo::cargo_version(&cargo).unwrap()
        );
        // The daemons (tabletd, widgets) only install their launcher with --gui.
        let script = fs::read_to_string(f.repo.join(p.installer_rel())).unwrap();
        if !script.contains("--gui") {
            let launcher = f.desktop(&format!("{}.desktop", p.desktop_prefix));
            assert!(launcher.is_file(), "{}: launcher", tool.key);
        }
        for u in &p.services {
            assert!(
                f.paths.unit_dir().join(u).is_file(),
                "{}: unit {u}",
                tool.key
            );
        }
        let s = cli_run(&f, &init, &runner, &["--json", "status", &tool.key]).json();
        assert_eq!(s["v2"]["installed"], true, "{}", tool.key);
        assert_eq!(s["v2"]["outdated"], false, "{}", tool.key);

        let r = cli_run(&f, &init, &runner, &["--json", "remove", &tool.key]);
        assert_eq!(r.code, 0, "{} : {} {}", tool.key, r.out, r.err);
        assert!(!dir.exists(), "{}: folder removed", tool.key);
        let left: Vec<String> = names(&f.paths.applications())
            .into_iter()
            .filter(|n| n.starts_with(&format!("{}.", p.desktop_prefix)))
            .collect();
        assert!(left.is_empty(), "{}: launchers restants {left:?}", tool.key);
        for u in &p.services {
            assert!(
                !f.paths.unit_dir().join(u).exists(),
                "{}: unit {u} removed",
                tool.key
            );
        }
    }
}

#[test]
fn dry_run_describes_without_touching_anything() {
    let f = Fixture::new(true);
    let init = RecordingInit::new().with_running("cosmic-tablet-mode.service");
    fs::create_dir_all(f.paths.unit_dir()).unwrap();
    fs::write(f.paths.unit_dir().join("cosmic-tablet-mode.service"), "").unwrap();
    let rr = RecordingRunner::default();
    let r = cli_run(
        &f,
        &init,
        &rr,
        &["--json", "--dry-run", "install", "tablet-mode"],
    );
    assert_eq!(r.code, 0, "{}", r.err);
    let v = r.json();
    assert_eq!(v["dry_run"], true);
    let plan = &v["plans"][0];
    assert_eq!(
        (plan["action"].as_str(), plan["gen"].as_str()),
        (Some("install"), Some("v2"))
    );
    assert_eq!(plan["executed"], false);
    let run = &plan["steps"][0];
    assert_eq!(run["kind"], "run");
    assert_eq!(run["cmd"]["argv"][0], "bash");
    assert!(run["cmd"]["argv"][1]
        .as_str()
        .unwrap()
        .ends_with("crates/tabletd/dist/install.sh"));
    assert_eq!(run["cmd"]["env"][0][0], "TABLETD_BIN");
    assert!(rr.ran.borrow().is_empty());
    assert!(init.calls().is_empty());
    assert!(!f.paths.share().exists() && f.systemctl_log().is_empty());
    let t = cli_run(&f, &init, &rr, &["-n", "remove", "tablet-mode"]);
    assert_eq!(t.code, 1, "nothing installed");
    assert!(t.err.contains("is not installed"), "{}", t.err);
}

#[test]
fn native_removal_works_without_sources() {
    let f = Fixture::new(true);
    let runner = f.runner();
    let init = RecordingInit::new();
    assert_eq!(
        cli_run(&f, &init, &runner, &["install", "widgets", "--v2"]).code,
        0
    );
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let opts = pop_manager::cli::Opts::default();
    let cmd = pop_manager::cli::Command::Remove("widgets".into());
    let code = pop_manager::cli::run(&ctx(&f, &init, &runner), &opts, &cmd, &mut out, &mut err);
    let (out, err) = (
        String::from_utf8(out).unwrap(),
        String::from_utf8(err).unwrap(),
    );
    assert_eq!(code, 0, "{out}{err}");
    assert!(out.contains("native removal"), "{out}");
    assert!(!f.app("widgets").exists());
    assert!(!f.desktop("com.github.cosmicwidgets.rs.desktop").exists());
    assert!(!f
        .paths
        .unit_dir()
        .join("cosmic-widgets-rs.service")
        .exists());
    assert_eq!(
        init.calls(),
        ["disable-now cosmic-widgets-rs.service", "daemon-reload"]
    );
    let cmd = pop_manager::cli::Command::Install("widgets".into());
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = pop_manager::cli::run(&ctx(&f, &init, &runner), &opts, &cmd, &mut out, &mut err);
    assert_eq!(code, 1);
    assert!(String::from_utf8(err)
        .unwrap()
        .contains("no installable generation here"));
}

#[test]
fn update_reinstalls_only_what_is_outdated() {
    let f = Fixture::new(true);
    let runner = f.runner();
    let init = RecordingInit::new();
    for t in ["maintenance", "organizer"] {
        assert_eq!(cli_run(&f, &init, &runner, &["install", t, "--v2"]).code, 0);
    }
    let r = cli_run(&f, &init, &runner, &["--json", "update"]);
    assert_eq!(r.code, 0);
    assert!(
        r.json()["plans"].as_array().unwrap().is_empty(),
        "everything is up to date"
    );

    set_crate_version(&f, "crates/organizer", "0.2.0");
    let s = cli_run(&f, &init, &runner, &["--json", "status", "organizer"]).json();
    assert_eq!(s["v2"]["version"], "1.3.1");
    assert_eq!(s["v2"]["available_version"], "0.2.0");
    assert_eq!(s["v2"]["outdated"], true);

    let r = cli_run(&f, &init, &runner, &["--json", "update"]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    let plans = r.json()["plans"].as_array().unwrap().clone();
    assert_eq!(plans.len(), 1);
    assert_eq!(
        (plans[0]["tool"].as_str(), plans[0]["action"].as_str()),
        (Some("organizer"), Some("update"))
    );
    assert_eq!(
        fs::read_to_string(f.app("organizer/VERSION"))
            .unwrap()
            .trim(),
        "0.2.0"
    );

    let r = cli_run(
        &f,
        &init,
        &runner,
        &["--json", "update", "maintenance", "--force"],
    );
    assert_eq!(r.json()["plans"].as_array().unwrap().len(), 1);
}

#[test]
fn update_restarts_a_running_v2_service() {
    let f = Fixture::new(true);
    let runner = f.runner();
    assert_eq!(
        cli_run(
            &f,
            &RecordingInit::new(),
            &runner,
            &["install", "widgets", "--v2"]
        )
        .code,
        0
    );
    set_crate_version(&f, "crates/widgets", "0.9.0");
    let init = RecordingInit::new().with_running("cosmic-widgets-rs.service");
    let r = cli_run(&f, &init, &runner, &["update", "widgets"]);
    assert_eq!(r.code, 0, "{}{}", r.out, r.err);
    assert_eq!(init.calls(), ["restart cosmic-widgets-rs.service"]);
}

#[test]
fn failing_installer_is_reported_and_exit_code_is_one() {
    let f = Fixture::new(true);
    let r = cli_run(
        &f,
        &RecordingInit::new(),
        &Failing,
        &["--json", "install", "maintenance", "--v2"],
    );
    assert_eq!(r.code, 1);
    let v = r.json();
    assert_eq!(v["ok"], false);
    assert_eq!(
        v["plans"][0]["results"][0]["output"][0],
        "simulated failure"
    );
    assert!(v["plans"][0]["results"][0]["message"]
        .as_str()
        .unwrap()
        .contains("code 3"));
}

#[test]
fn port_key_and_flags_must_agree() {
    let f = Fixture::new(true);
    let r = cli_run(
        &f,
        &RecordingInit::new(),
        &f.runner(),
        &["-n", "install", "maintenance-rs", "--v1"],
    );
    assert_eq!(r.code, 1);
    assert!(r.err.contains("forces v2"), "{}", r.err);
    let r = cli_run(
        &f,
        &RecordingInit::new(),
        &f.runner(),
        &["-n", "--json", "install", "maintenance-rs"],
    );
    assert_eq!(r.json()["plans"][0]["gen"], "v2");
}

#[test]
fn hostile_names_never_reach_a_command() {
    let f = Fixture::new(true);
    let rr = RecordingRunner::default();
    for name in [
        "x; touch /tmp/pwned",
        "$(id)",
        "../crates/sync",
        "sync/../../x",
        "--v2",
    ] {
        for cmd in ["install", "remove", "update"] {
            let args: Vec<&str> = if name.starts_with("--") {
                vec![cmd, "--", name]
            } else {
                vec![cmd, name]
            };
            let parsed =
                pop_manager::cli::parse(&args.iter().map(|s| s.to_string()).collect::<Vec<_>>());
            if parsed.is_err() {
                continue;
            }
            let r = cli_run(&f, &RecordingInit::new(), &rr, &args);
            assert_eq!(r.code, 1, "{args:?}");
        }
    }
    assert!(rr.ran.borrow().is_empty());
}

#[test]
fn bench_runner_sees_the_fake_systemctl_and_the_temporary_home() {
    // Safeguard: an installer run by the bench cannot reach the real
    // systemctl nor the real HOME.
    use pop_manager::runner::{Cmd, Runner};
    let f = Fixture::new(false);
    let cmd = Cmd {
        argv: vec![
            "sh".into(),
            "-c".into(),
            "command -v systemctl; echo $HOME".into(),
        ],
        cwd: None,
        env: vec![],
    };
    let mut out = String::new();
    f.runner()
        .run(&cmd, &mut |l| out.push_str(&format!("{l}\n")))
        .unwrap();
    assert!(out.starts_with(&f.shim.display().to_string()), "{out}");
    assert!(out.contains(&f.home.display().to_string()), "{out}");
}

#[test]
fn pop_manager_installs_its_command_line_and_a_link_and_removes_only_its_own() {
    let f = Fixture::new(true);
    let arch = std::env::consts::ARCH;
    support::write_exec(
        &f.repo.join(format!(
            "crates/pop-manager/dist/bin/{arch}/cosmic-pop-manager"
        )),
        "#!/bin/sh\necho cli\n",
    );
    let init = RecordingInit::new();
    let runner = f.runner();
    let r = cli_run(&f, &init, &runner, &["install", "pop-manager", "--v2"]);
    assert_eq!(r.code, 0, "{} {}", r.out, r.err);
    assert!(f.app("pop-manager/cosmic-pop-manager-gui").is_file());
    assert!(f.app("pop-manager/cosmic-pop-manager").is_file());
    let link = f.home.join(".local/bin/cosmic-pop-manager");
    assert_eq!(
        fs::read_link(&link).unwrap(),
        f.app("pop-manager/cosmic-pop-manager")
    );
    assert!(f.desktop("com.github.popmanager.rs.desktop").is_file());
    let r = cli_run(&f, &init, &runner, &["remove", "pop-manager"]);
    assert_eq!(r.code, 0, "{} {}", r.out, r.err);
    assert!(!link.exists() && fs::symlink_metadata(&link).is_err());
    assert!(!f.app("pop-manager").exists());
    support::write_exec(&f.home.join(".local/bin/autre"), "#!/bin/sh\n");
    std::os::unix::fs::symlink(f.home.join(".local/bin/autre"), &link).unwrap();
    let r = cli_run(&f, &init, &runner, &["install", "pop-manager", "--v2"]);
    assert_eq!(r.code, 0);
    cli_run(&f, &init, &runner, &["remove", "pop-manager"]);
    assert!(f.home.join(".local/bin/autre").is_file());
}

#[test]
fn tablet_mode_installs_the_settings_next_to_the_daemon_and_removes_everything() {
    let f = Fixture::new(true);
    let arch = std::env::consts::ARCH;
    support::write_exec(
        &f.repo.join(format!(
            "crates/tabletd/dist/bin/{arch}/cosmic-tablet-settings"
        )),
        "#!/bin/sh\necho settings\n",
    );
    let init = RecordingInit::new();
    let runner = f.runner();
    let r = cli_run(&f, &init, &runner, &["install", "tablet-mode", "--v2"]);
    assert_eq!(r.code, 0, "{} {}", r.out, r.err);
    assert!(f.app("tablet-mode/cosmic-tabletd").is_file());
    assert!(f.app("tablet-mode/cosmic-tablet-settings").is_file());
    for d in [
        "com.github.cosmictabletmode.rs.desktop",
        "com.github.cosmictabletmode.rs.PanelButton.desktop",
    ] {
        assert!(f.desktop(d).is_file(), "{d}");
    }
    let launcher = fs::read_to_string(f.desktop("com.github.cosmictabletmode.rs.desktop")).unwrap();
    assert!(
        launcher.contains("pop-tools/apps/tablet-mode/cosmic-tablet-settings"),
        "{launcher}"
    );
    assert!(!f.home.join(".config/cosmic").exists());
    let r = cli_run(&f, &init, &runner, &["remove", "tablet-mode"]);
    assert_eq!(r.code, 0, "{} {}", r.out, r.err);
    assert!(!f.app("tablet-mode").exists());
    assert!(names(&f.paths.applications())
        .iter()
        .all(|n| !n.starts_with("com.github.cosmictabletmode.rs")));
}

#[test]
fn tablet_mode_without_a_settings_binary_still_installs_the_daemon() {
    let f = Fixture::new(true);
    let init = RecordingInit::new();
    let runner = f.runner();
    let r = cli_run(&f, &init, &runner, &["install", "tablet-mode", "--v2"]);
    assert_eq!(r.code, 0, "{} {}", r.out, r.err);
    assert!(f.app("tablet-mode/cosmic-tabletd").is_file());
    assert!(!f.app("tablet-mode/cosmic-tablet-settings").exists());
}

#[test]
fn widgets_installs_the_settings_next_to_the_daemon_and_removes_everything() {
    let f = Fixture::new(true);
    let arch = std::env::consts::ARCH;
    support::write_exec(
        &f.repo.join(format!(
            "crates/widgets/dist/bin/{arch}/cosmic-widgets-settings"
        )),
        "#!/bin/sh\necho settings\n",
    );
    let init = RecordingInit::new();
    let runner = f.runner();
    let r = cli_run(&f, &init, &runner, &["install", "widgets", "--v2"]);
    assert_eq!(r.code, 0, "{} {}", r.out, r.err);
    assert!(f.app("widgets/cosmic-widgets").is_file());
    assert!(f.app("widgets/cosmic-widgets-settings").is_file());
    let launcher = fs::read_to_string(f.desktop("com.github.cosmicwidgets.rs.Settings.desktop"))
        .expect("settings launcher");
    assert!(
        launcher.contains("Exec=")
            && launcher.contains("pop-tools/apps/widgets/cosmic-widgets-settings")
            && !launcher.contains("__EXEC__"),
        "{launcher}"
    );
    let r = cli_run(&f, &init, &runner, &["remove", "widgets"]);
    assert_eq!(r.code, 0, "{} {}", r.out, r.err);
    assert!(!f.app("widgets").exists());
    assert!(names(&f.paths.applications())
        .iter()
        .all(|n| !n.starts_with("com.github.cosmicwidgets.rs")));
}

#[test]
fn widgets_without_a_settings_binary_still_installs_the_daemon() {
    let f = Fixture::new(true);
    let init = RecordingInit::new();
    let runner = f.runner();
    let r = cli_run(&f, &init, &runner, &["install", "widgets", "--v2"]);
    assert_eq!(r.code, 0, "{} {}", r.out, r.err);
    assert!(f.app("widgets/cosmic-widgets").is_file());
    assert!(!f.app("widgets/cosmic-widgets-settings").exists());
    assert!(!f
        .desktop("com.github.cosmicwidgets.rs.Settings.desktop")
        .exists());
}
