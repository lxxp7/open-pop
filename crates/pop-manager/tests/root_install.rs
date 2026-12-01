//! Root `install.sh`: table consistent with the manifest, v1/v2 choice,
//! dry run and execution in a temporary HOME (minimal PATH, no real cargo:
//! nothing can build or touch the session).

mod support;

use std::fs;
use std::process::{Command, Output};
use support::{write_exec, Fixture};

fn run(f: &Fixture, with_cargo: bool, extra_env: &[(&str, String)], args: &[&str]) -> Output {
    let mut c = Command::new("bash");
    c.env_clear()
        .env("HOME", &f.home)
        .env("PATH", f.script_path(with_cargo))
        .env("XDG_RUNTIME_DIR", f.tmp.path().join("run"))
        .arg(f.repo.join("install.sh"))
        .args(args);
    for (k, v) in extra_env {
        c.env(k, v);
    }
    c.output().unwrap()
}

fn plain(b: &[u8]) -> String {
    let s = String::from_utf8_lossy(b);
    let mut out = String::new();
    let mut it = s.chars().peekable();
    while let Some(c) = it.next() {
        if c == '\u{1b}' {
            for n in it.by_ref() {
                if n == 'm' {
                    break;
                }
            }
        } else {
            out.push(c);
        }
    }
    out
}

#[test]
fn syntax_is_clean() {
    let f = Fixture::new(true);
    let st = Command::new("bash")
        .arg("-n")
        .arg(f.repo.join("install.sh"))
        .status()
        .unwrap();
    assert!(st.success());
}

#[test]
fn tool_table_matches_the_manifest() {
    let f = Fixture::new(true);
    let sh = fs::read_to_string(f.repo.join("install.sh")).unwrap();
    // Lines `  "key|name|desc|crate|bin|env"` of the TOOLS array.
    let rows: Vec<Vec<&str>> = sh
        .lines()
        .filter(|l| l.starts_with("  \"") && l.ends_with('"') && l.matches('|').count() == 5)
        .map(|l| l.trim().trim_matches('"').split('|').collect())
        .collect();
    assert_eq!(
        rows.len(),
        f.manifest.tools.len(),
        "one line per manifest tool"
    );
    for t in &f.manifest.tools {
        let row = rows
            .iter()
            .find(|r| r[0] == t.key)
            .unwrap_or_else(|| panic!("{} absent", t.key));
        match &t.v2 {
            Some(p) => {
                assert_eq!(
                    (row[3], row[4], row[5]),
                    (&*p.crate_dir, &*p.bin, &*p.bin_env),
                    "{}",
                    t.key
                );
                let real = support::workspace().join(p.installer_rel());
                assert!(real.is_file(), "{}: real crate with installer", t.key);
            }
            None => panic!("{}: no crate", t.key),
        }
    }
}

#[test]
fn v2_by_default_when_a_release_binary_exists() {
    let f = Fixture::new(true);
    let o = run(&f, false, &[], &["--dry-run", "maintenance"]);
    let out = plain(&o.stdout);
    assert!(o.status.success(), "{out}");
    assert!(out.contains("Maintenance"), "{out}");
    assert!(out.contains("MAINTENANCE_BIN="), "{out}");
    assert!(out.contains("crates/maintenance/dist/install.sh"), "{out}");
    assert!(!f.paths.share().exists());
}

#[test]
fn cargo_alone_is_enough_for_v2_and_nothing_is_compiled_in_dry_run() {
    let f = Fixture::new(false);
    let o = run(&f, true, &[], &["--dry-run", "widgets"]);
    let out = plain(&o.stdout);
    assert!(out.contains("Desktop Widgets"), "{out}");
    assert!(
        !out.contains("WIDGETS_BIN="),
        "no ready binary to pass on: {out}"
    );
    let o = run(&f, true, &[], &["--list"]);
    let out = plain(&o.stdout);
    assert!(out.contains("source: build with cargo"), "{out}");
}

#[test]
fn user_provided_binary_variable_is_honoured() {
    let f = Fixture::new(false);
    let bin = f.tmp.path().join("mon-widgets");
    write_exec(&bin, "#!/bin/sh\n");
    let o = run(
        &f,
        false,
        &[("WIDGETS_BIN", bin.display().to_string())],
        &["--list"],
    );
    assert!(plain(&o.stdout).contains("binary provided by WIDGETS_BIN"));
}

#[test]
fn real_runs_install_into_the_temporary_home_only() {
    let f = Fixture::new(true);
    let o = run(&f, false, &[], &["maintenance"]);
    assert!(
        o.status.success(),
        "{}{}",
        plain(&o.stdout),
        plain(&o.stderr)
    );
    assert!(f.app("maintenance/cosmic-maintenance").is_file());
    assert_eq!(
        fs::read_to_string(f.app("maintenance/VERSION"))
            .unwrap()
            .trim(),
        "0.1.0"
    );
}

#[test]
fn bad_usage_and_unknown_tools() {
    let f = Fixture::new(true);
    assert_eq!(run(&f, false, &[], &["--nope"]).status.code(), Some(2));
    let o = run(&f, false, &[], &["--dry-run", "nope; id"]);
    assert!(!o.status.success());
    assert!(plain(&o.stdout).contains("Unknown tool"));
    let o = run(&f, false, &[], &["--help"]);
    assert!(plain(&o.stdout).contains("--dry-run"));
}

#[test]
fn rust_only_tool_installs_from_cargo_or_a_binary() {
    let f = Fixture::new(true);
    let o = run(&f, false, &[], &["--dry-run", "osk"]);
    let out = plain(&o.stdout);
    assert!(o.status.success(), "{out}");
    assert!(out.contains("On-screen Keyboard"), "{out}");
    assert!(out.contains("crates/osk/dist/install.sh"), "{out}");
}
