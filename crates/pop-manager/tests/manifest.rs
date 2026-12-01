//! The manifest must only declare ports that really exist: every `rust`
//! field is cross-checked against the crate, its `dist/install.sh` and the
//! shipped `.desktop` / systemd unit files (no assumptions).

use pop_manager::manifest::{Gen, Manifest};
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .unwrap()
}

fn manifest() -> Manifest {
    Manifest::load(&root().join("manifest.json")).expect("manifest.json valide")
}

fn read(p: &Path) -> String {
    fs::read_to_string(p).unwrap_or_else(|e| panic!("read {}: {e}", p.display()))
}

/// `name = "..."` values of the `[[bin]]` targets of a Cargo.toml.
fn bin_names(cargo_toml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut in_bin = false;
    for line in cargo_toml.lines() {
        let l = line.trim();
        if l.starts_with('[') {
            in_bin = l == "[[bin]]";
        } else if in_bin {
            if let Some(rest) = l.strip_prefix("name") {
                if let Some(v) = rest.trim_start().strip_prefix('=') {
                    out.push(v.trim().trim_matches('"').to_string());
                }
            }
        }
    }
    out
}

#[test]
fn every_rust_entry_matches_a_real_crate_and_installer() {
    let root = root();
    let m = manifest();
    let ports: Vec<_> = m
        .tools
        .iter()
        .filter_map(|t| t.v2.as_ref().map(|p| (t, p)))
        .collect();
    assert!(
        ports.len() >= 7,
        "at least the 7 shipped ports: {}",
        ports.len()
    );
    for (tool, p) in ports {
        let ctx = &tool.key;
        let crate_dir = root.join(&p.crate_dir);
        let cargo = read(&crate_dir.join("Cargo.toml"));
        assert!(
            bin_names(&cargo).contains(&p.bin),
            "{ctx}: binary {} missing from [[bin]] of {}/Cargo.toml",
            p.bin,
            p.crate_dir
        );

        let installer = root.join(p.installer_rel());
        assert!(
            installer.is_file(),
            "{ctx}: {} not found",
            p.installer_rel()
        );
        let mode = fs::metadata(&installer).unwrap().permissions().mode();
        assert!(mode & 0o111 != 0, "{ctx}: installer not executable");
        let ok = Command::new("bash")
            .arg("-n")
            .arg(&installer)
            .status()
            .unwrap();
        assert!(ok.success(), "{ctx}: bash -n failed");

        let sh = read(&installer);
        for (what, needle) in [
            ("BIN", format!("BIN=\"{}\"", p.bin)),
            ("APP_ID", format!("APP_ID=\"{}\"", p.desktop_prefix)),
            ("TOOL_KEY", format!("TOOL_KEY=\"{}\"", tool.key)),
            (
                "INSTALL_DIR_NAME",
                format!("INSTALL_DIR_NAME=\"{}\"", p.install_dir),
            ),
            ("binary variable", format!("${{{}:-}}", p.bin_env)),
        ] {
            assert!(
                sh.contains(&needle),
                "{ctx} : {what} ≠ install.sh (attendu {needle})"
            );
        }
        assert!(
            sh.contains("uninstall"),
            "{ctx}: install.sh without uninstall"
        );

        let dist = crate_dir.join("dist");
        assert!(
            dist.join(format!("{}.desktop", p.desktop_prefix)).is_file(),
            "{ctx}: launcher {}.desktop missing from dist/",
            p.desktop_prefix
        );
        for u in &p.services {
            assert!(dist.join(u).is_file(), "{ctx}: unit {u} missing from dist/");
            assert!(
                sh.contains(u.trim_end_matches(".service").trim_end_matches(".timer")),
                "{ctx}: install.sh does not mention {u}"
            );
        }
        match tool.v1.as_ref() {
            Some(v1) => {
                // A v2 unit must not share the name of a v1 unit.
                for u in &p.services {
                    assert!(!v1.services.contains(u), "{ctx}: {u} collides with v1");
                }
                // Conflicts: v1 units, disabled by install.sh.
                for c in &p.conflicts {
                    assert!(v1.services.contains(c), "{ctx}: conflict {c} unknown to v1");
                    assert!(sh.contains(c), "{ctx}: install.sh does not disable {c}");
                }
                if v1.services.is_empty() {
                    assert!(
                        p.conflicts.is_empty(),
                        "{ctx}: conflicts without v1 service"
                    );
                }
                assert!(
                    root.join(tool.installer_rel(Gen::V1).unwrap()).is_file(),
                    "{ctx} : installeur v1"
                );
            }
            // Rust-native tool (virtual keyboard): nothing to disable, nothing to compare.
            None => assert!(p.conflicts.is_empty(), "{ctx}: conflicts without v1"),
        }
    }
}

#[test]
fn every_crate_installer_is_registered() {
    let root = root();
    let m = manifest();
    let declared: Vec<String> = m
        .tools
        .iter()
        .filter_map(|t| t.v2.as_ref())
        .map(|p| p.crate_dir.clone())
        .collect();
    for entry in fs::read_dir(root.join("crates")).unwrap().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if entry.path().join("dist/install.sh").is_file() {
            assert!(
                declared.contains(&format!("crates/{name}")),
                "crates/{name} has a dist/install.sh but is not in manifest.json"
            );
        }
    }
}

#[test]
fn embedded_manifest_is_the_repo_manifest() {
    assert_eq!(
        pop_manager::manifest::EMBEDDED,
        read(&root().join("manifest.json"))
    );
}

#[test]
fn pop_manager_is_a_declared_port_with_a_separate_gtk_binary() {
    let root = root();
    let m = manifest();
    let tool = m.tools.iter().find(|t| t.key == "pop-manager").unwrap();
    let p = tool.v2.as_ref().expect("pop-manager has a rust block");
    assert_eq!(
        (p.crate_dir.as_str(), p.bin.as_str()),
        ("crates/pop-manager", "cosmic-pop-manager-gui")
    );
    let cargo = read(&root.join("crates/pop-manager/Cargo.toml"));
    let bins = bin_names(&cargo);
    assert!(bins.contains(&"cosmic-pop-manager".to_string()));
    // The interface is behind the `gui` feature: the CLI stays GTK-free.
    assert!(cargo.contains("required-features = [\"gui\"]"));
}

#[test]
fn tablet_mode_is_a_single_entry_covering_the_daemon_and_the_settings() {
    let root = root();
    let text = read(&root.join("manifest.json"));
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    let tablets: Vec<_> = v["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["key"].as_str().unwrap().starts_with("tablet-mode"))
        .collect();
    assert_eq!(tablets.len(), 1, "no more legacy tablet-mode-rs entry");
    assert_eq!(tablets[0]["rust"]["key"], "tablet-mode-rs");

    let sh = read(&root.join("crates/tabletd/dist/install.sh"));
    assert!(sh.contains("GUI_BIN=\"cosmic-tablet-settings\""));
    let cargo = read(&root.join("crates/tablet-settings/Cargo.toml"));
    assert!(bin_names(&cargo).contains(&"cosmic-tablet-settings".to_string()));
    let m = manifest();
    let port = m
        .tools
        .iter()
        .find(|t| t.key == "tablet-mode")
        .unwrap()
        .v2
        .clone()
        .unwrap();
    let dist = root.join("crates/tabletd/dist");
    for f in [
        format!("{}.desktop", port.desktop_prefix),
        format!("{}.PanelButton.desktop", port.desktop_prefix),
    ] {
        assert!(dist.join(&f).is_file(), "{f} absent de dist/");
    }
    let button = read(&dist.join(format!("{}.PanelButton.desktop", port.desktop_prefix)));
    assert!(button.contains(&format!("cosmic-panel-button {}\n", port.desktop_prefix)));
    // Same version: the VERSION marker comes from the daemon's Cargo.toml.
    let ver = |c: &str| pop_manager::repo::cargo_version(c).unwrap();
    assert_eq!(
        ver(&cargo),
        ver(&read(&root.join("crates/tabletd/Cargo.toml")))
    );
}

#[test]
fn extra_bins_are_real_binaries_that_the_installer_picks_up() {
    let root = root();
    let m = manifest();
    let mut all_bins: Vec<String> = Vec::new();
    for entry in fs::read_dir(root.join("crates")).unwrap().flatten() {
        if let Ok(c) = fs::read_to_string(entry.path().join("Cargo.toml")) {
            all_bins.extend(bin_names(&c));
        }
    }
    for p in m.tools.iter().filter_map(|t| t.v2.as_ref()) {
        let sh = read(&root.join(p.installer_rel()));
        for b in p.all_bins() {
            assert!(
                all_bins.contains(&b.to_string()),
                "{}: binary {b} not found",
                p.key
            );
            assert!(
                sh.contains(&format!("\"{b}\"")),
                "{}: install.sh does not know {b}",
                p.key
            );
        }
    }
}

#[test]
fn widgets_is_a_single_entry_covering_the_daemon_and_the_settings() {
    let root = root();
    let text = read(&root.join("manifest.json"));
    let v: serde_json::Value = serde_json::from_str(&text).unwrap();
    let widgets: Vec<_> = v["tools"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|t| t["key"].as_str().unwrap().starts_with("widgets"))
        .collect();
    assert_eq!(widgets.len(), 1);
    assert_eq!(widgets[0]["rust"]["key"], "widgets-rs");

    let sh = read(&root.join("crates/widgets/dist/install.sh"));
    assert!(sh.contains("GUI_BIN=\"cosmic-widgets-settings\""));
    assert!(sh.contains("--no-gui"));
    let cargo = read(&root.join("crates/widgets-settings/Cargo.toml"));
    assert!(bin_names(&cargo).contains(&"cosmic-widgets-settings".to_string()));
    let port = manifest()
        .tools
        .iter()
        .find(|t| t.key == "widgets")
        .unwrap()
        .v2
        .clone()
        .unwrap();
    let desktop = root.join(format!(
        "crates/widgets/dist/{}.Settings.desktop",
        port.desktop_prefix
    ));
    assert!(desktop.is_file(), "{}", desktop.display());
    let ui = read(&root.join("crates/widgets-settings/src/ui.rs"));
    assert!(ui.contains(&format!(
        "APP_ID: &str = \"{}.Settings\"",
        port.desktop_prefix
    )));
    // Same version: the VERSION marker comes from the daemon's Cargo.toml.
    let ver = |c: &str| pop_manager::repo::cargo_version(c).unwrap();
    assert_eq!(
        ver(&cargo),
        ver(&read(&root.join("crates/widgets/Cargo.toml")))
    );
}

#[test]
fn release_script_is_valid_and_never_publishes_by_default() {
    let root = root();
    let script = root.join("scripts/make-release.sh");
    let mode = fs::metadata(&script).unwrap().permissions().mode();
    assert!(mode & 0o111 != 0, "make-release.sh not executable");
    let ok = Command::new("bash")
        .arg("-n")
        .arg(&script)
        .status()
        .unwrap();
    assert!(ok.success());
    let sh = read(&script);
    // `gh release create` is only reached behind --publish.
    let create = sh.find("gh release create \"$tag\"").unwrap();
    let guard = sh.find("if [[ \"$publish\" != yes ]]").unwrap();
    assert!(
        guard < create,
        "publishing must come after the --publish guard"
    );
    let version = read(&root.join("VERSION"));
    assert!(pop_manager::release::is_valid_tag(&format!(
        "v{}",
        version.trim()
    )));
}
