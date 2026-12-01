//! The real `cosmic-pop-manager` binary, run as a subprocess in a fully
//! isolated environment (temporary HOME, fake `systemctl` alone visible in
//! PATH together with the essential system tools).

mod support;

use std::process::{Command, Output};
use support::Fixture;

fn bin(f: &Fixture, args: &[&str]) -> Output {
    // PATH: the fake systemctl first; the rest comes from /usr/bin:/bin where
    // bash, sed, install... live (no cargo => no build possible).
    Command::new(env!("CARGO_BIN_EXE_cosmic-pop-manager"))
        .env_clear()
        .env("HOME", &f.home)
        .env("PATH", format!("{}:/usr/bin:/bin", f.shim.display()))
        .env("XDG_RUNTIME_DIR", f.tmp.path().join("run"))
        .arg("--repo")
        .arg(&f.repo)
        .args(args)
        .output()
        .unwrap()
}

fn text(b: &[u8]) -> String {
    String::from_utf8_lossy(b).into_owned()
}

#[test]
fn usage_errors_exit_2_and_help_exits_0() {
    let f = Fixture::new(true);
    let o = bin(&f, &["frobnicate"]);
    assert_eq!(o.status.code(), Some(2));
    assert!(text(&o.stderr).contains("unknown command"));
    let o = bin(&f, &["--help"]);
    assert_eq!(o.status.code(), Some(0));
    assert!(text(&o.stdout).contains("switch <tool> v1|v2"));
    let o = bin(&f, &["--version"]);
    assert!(text(&o.stdout).starts_with("cosmic-pop-manager 0.1.0"));
}

#[test]
fn list_json_and_dry_run_do_not_modify_the_home() {
    let f = Fixture::new(true);
    let o = bin(&f, &["--json", "list"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o.stderr));
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert!(v["tools"].as_array().unwrap().len() >= 8);

    let o = bin(&f, &["--dry-run", "install", "widgets"]);
    assert_eq!(o.status.code(), Some(0));
    let out = text(&o.stdout);
    assert!(out.contains("[simulation"), "{out}");
    assert!(out.contains("crates/widgets/dist/install.sh"), "{out}");
    assert!(!f.paths.share().exists(), "dry-run writes nothing");
}

#[test]
fn real_install_and_remove_through_the_binary() {
    let f = Fixture::new(true);
    {
        let o = bin(&f, &["install", "widgets", "--v2"]);
        assert_eq!(
            o.status.code(),
            Some(0),
            "{}{}",
            text(&o.stdout),
            text(&o.stderr)
        );
    }
    assert!(f.app("widgets/cosmic-widgets").is_file());
    let o = bin(&f, &["remove", "widgets", "--all"]);
    assert_eq!(
        o.status.code(),
        Some(0),
        "{}{}",
        text(&o.stdout),
        text(&o.stderr)
    );
    assert!(!f.share("cosmic-widgets").exists() && !f.app("widgets").exists());
}

#[test]
fn the_command_line_binary_links_no_gtk() {
    // The interface is a separate binary: the command line must pull in no
    // graphical library (it also serves on a headless server).
    let bytes = std::fs::read(env!("CARGO_BIN_EXE_cosmic-pop-manager")).unwrap();
    let contains = |needle: &[u8]| bytes.windows(needle.len()).any(|w| w == needle);
    for lib in [
        &b"libgtk"[..],
        b"libgdk",
        b"libglib",
        b"libgio",
        b"libpango",
    ] {
        assert!(
            !contains(lib),
            "{} is linked into the CLI",
            String::from_utf8_lossy(lib)
        );
    }
}
