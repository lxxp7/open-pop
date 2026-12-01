//! Release binaries: the real `cosmic-pop-manager` against a **fake `gh`**
//! (bench script serving local assets). No real `gh`, no real
//! session: temporary HOME, fake `systemctl`, reduced PATH.

mod support;

use std::fs;
use std::process::{Command, Output};
use support::{FakeGh, Fixture};

fn bin(f: &Fixture, args: &[&str]) -> Output {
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

fn text(o: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&o.stdout),
        String::from_utf8_lossy(&o.stderr)
    )
}

fn leftovers(f: &Fixture) -> Vec<String> {
    fs::read_dir(f.home.join(".cache/pop-manager"))
        .map(|d| {
            d.flatten()
                .map(|e| e.file_name().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn installs_a_verified_release_binary_without_cargo() {
    let f = Fixture::new(false);
    let gh = FakeGh::of(&f);
    gh.publish(&f, "v2.0.0", "9.9.9");
    let o = bin(&f, &["install", "widgets", "--v2"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    let out = text(&o);
    assert!(
        out.contains("SHA-256 verified: cosmic-widgets-x86_64"),
        "{out}"
    );
    let installed = f.app("widgets/cosmic-widgets");
    assert!(installed.is_file());
    assert!(fs::read_to_string(&installed).unwrap().contains("9.9.9"));
    // The marker reflects the release, not the clone's Cargo.toml.
    assert_eq!(
        fs::read_to_string(f.app("widgets/VERSION")).unwrap().trim(),
        "9.9.9"
    );
    // Exact command shapes: `--` before the tag, patterns without wildcard.
    let dl = gh.downloads();
    assert_eq!(dl.len(), 2, "{dl:?}");
    assert!(
        dl[0].ends_with("--pattern SHA256SUMS --pattern VERSIONS -- v2.0.0"),
        "{dl:?}"
    );
    assert!(dl[1].ends_with(
        "--pattern cosmic-widgets-x86_64 --pattern cosmic-widgets-settings-x86_64 -- v2.0.0"
    ));
    assert!(dl.iter().all(|c| c.contains("--repo lxxp7/open-pop")));
    assert!(
        leftovers(&f).is_empty(),
        "working folder removed: {:?}",
        leftovers(&f)
    );
}

#[test]
fn a_wrong_checksum_is_a_hard_refusal_and_nothing_is_installed() {
    let f = Fixture::new(false);
    let gh = FakeGh::of(&f);
    gh.publish(&f, "v2.0.0", "9.9.9");
    gh.corrupt("cosmic-widgets-x86_64");
    let o = bin(&f, &["install", "widgets", "--v2"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(text(&o).contains("SHA-256 sum"), "{}", text(&o));
    assert!(!f.app("widgets").exists());
    assert!(!f.desktop("com.github.cosmicwidgets.rs.desktop").exists());
    assert!(leftovers(&f).is_empty());
}

#[test]
fn an_asset_missing_from_the_sums_or_the_release_is_refused() {
    let f = Fixture::new(false);
    let gh = FakeGh::of(&f);
    gh.publish(&f, "v2.0.0", "9.9.9");
    gh.forget_sum("cosmic-widgets-x86_64");
    let o = bin(&f, &["install", "widgets", "--v2"]);
    assert_eq!(o.status.code(), Some(1), "{}", text(&o));
    assert!(!f.app("widgets").exists());

    gh.publish(&f, "v2.0.0", "9.9.9");
    gh.remove_asset("cosmic-widgets-x86_64"); // listed in the sums, no longer published
    let o = bin(&f, &["install", "widgets", "--v2"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(!f.app("widgets").exists());
}

#[test]
fn unusable_github_states_are_reported_clearly() {
    let f = Fixture::new(false);
    let gh = FakeGh::of(&f);
    let o = bin(&f, &["install", "widgets", "--v2"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(text(&o).contains("no release published"), "{}", text(&o));
    gh.publish(&f, "v2.0.0", "9.9.9");
    gh.unauthenticated();
    let o = bin(&f, &["install", "widgets", "--v2"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(text(&o).contains("gh auth login"), "{}", text(&o));
    assert!(!f.app("widgets").exists());
}

#[test]
fn network_down_and_odd_tags_never_reach_the_downloader() {
    let f = Fixture::new(false);
    let gh = FakeGh::of(&f);
    gh.publish(&f, "v2.0.0", "9.9.9");
    gh.set_tag("v2.0.0;touch-pwned");
    let o = bin(&f, &["install", "widgets", "--v2"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(text(&o).contains("unexpected release tag"), "{}", text(&o));
    assert!(gh.downloads().is_empty(), "{:?}", gh.downloads());
    gh.set_tag("v2.0.0");
    gh.network_down();
    let o = bin(&f, &["install", "widgets", "--v2"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(text(&o).contains("api.github.com"), "{}", text(&o));
}

#[test]
fn offline_and_dry_run_download_nothing() {
    let f = Fixture::new(false);
    let gh = FakeGh::of(&f);
    gh.publish(&f, "v2.0.0", "9.9.9");
    let o = bin(&f, &["--offline", "install", "widgets", "--v2"]);
    assert_eq!(o.status.code(), Some(1));
    assert!(gh.calls().is_empty(), "{:?}", gh.calls());
    let o = bin(&f, &["--dry-run", "install", "widgets", "--v2"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(text(&o).contains("release v2.0.0"), "{}", text(&o));
    assert_eq!(gh.downloads().len(), 1, "only the sums are read");
    assert!(!f.home.join(".local").exists());
}

#[test]
fn update_follows_the_release_not_the_clone() {
    let f = Fixture::new(false);
    let gh = FakeGh::of(&f);
    gh.publish(&f, "v2.0.0", "9.9.9");
    assert_eq!(
        bin(&f, &["install", "widgets", "--v2"]).status.code(),
        Some(0)
    );
    let before = gh.downloads().len();
    let o = bin(&f, &["update", "widgets", "--v2"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(text(&o).contains("up to date"), "{}", text(&o));
    assert_eq!(gh.downloads().len(), before + 1);
    gh.publish(&f, "v2.1.0", "9.10.0");
    let o = bin(&f, &["update", "widgets", "--v2"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(fs::read_to_string(f.app("widgets/cosmic-widgets"))
        .unwrap()
        .contains("9.10.0"));
    assert_eq!(
        fs::read_to_string(f.app("widgets/VERSION")).unwrap().trim(),
        "9.10.0"
    );
    let o = bin(&f, &["--check", "--json", "status", "widgets"]);
    let v: serde_json::Value = serde_json::from_slice(&o.stdout).unwrap();
    assert_eq!(v["v2"]["available_version"], "9.10.0");
    assert_eq!(v["v2"]["outdated"], false);
}

#[test]
fn companions_are_fetched_and_installed_with_the_main_binary() {
    let f = Fixture::new(false);
    let gh = FakeGh::of(&f);
    gh.publish(&f, "v2.0.0", "9.9.9");
    let o = bin(&f, &["install", "tablet-mode", "--v2"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(f.app("tablet-mode/cosmic-tabletd").is_file());
    assert!(f.app("tablet-mode/cosmic-tablet-settings").is_file());
    let o = bin(&f, &["install", "pop-manager", "--v2"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(f.app("pop-manager/cosmic-pop-manager-gui").is_file());
    assert!(f.app("pop-manager/cosmic-pop-manager").is_file());
}

#[test]
fn a_local_binary_still_wins_over_the_release() {
    let f = Fixture::new(true);
    let gh = FakeGh::of(&f);
    gh.publish(&f, "v2.0.0", "9.9.9");
    let o = bin(&f, &["install", "widgets", "--v2"]);
    assert_eq!(o.status.code(), Some(0), "{}", text(&o));
    assert!(fs::read_to_string(f.app("widgets/cosmic-widgets"))
        .unwrap()
        .contains("factice"));
    assert_eq!(
        gh.downloads().len(),
        1,
        "only the sums: no binary downloaded"
    );
}
