//! `list` / `status` in a temporary HOME, with a fake service manager: read-only,
//! no modifying call.

mod support;

use pop_manager::cli::{self, Command, Opts};
use pop_manager::runner::ProcessRunner;
use pop_manager::testing::RecordingInit;
use support::{cli_run, ctx, Fixture};

#[test]
fn list_json_describes_every_tool_and_both_generations() {
    let f = Fixture::new(true);
    let init = RecordingInit::new();
    let r = cli_run(&f, &init, &f.runner(), &["--json", "list"]);
    assert_eq!(r.code, 0);
    let v = r.json();
    let tools = v["tools"].as_array().unwrap();
    assert_eq!(tools.len(), f.manifest.tools.len());
    let tablet = tools.iter().find(|t| t["key"] == "tablet-mode").unwrap();
    assert_eq!(tablet["port_key"], "tablet-mode-rs");
    assert_eq!(tablet["v2"]["installed"], false);
    assert_eq!(tablet["v2"]["availability"]["kind"], "prebuilt");
    assert_eq!(tablet["v2"]["available_version"], "0.1.0");
    assert_eq!(tablet["recommended"], "v2");
    assert!(init.calls().is_empty());
}

#[test]
fn status_by_port_key_and_text_output() {
    let f = Fixture::new(true);
    let r = cli_run(
        &f,
        &RecordingInit::new(),
        &f.runner(),
        &["status", "widgets-rs"],
    );
    assert_eq!(r.code, 0);
    assert!(r.out.contains("Desktop Widgets (widgets)"), "{}", r.out);
    assert!(r.out.contains("v2: not installed"), "{}", r.out);
    assert!(r.out.contains("ready release binary"), "{}", r.out);
}

#[test]
fn unknown_or_hostile_names_are_refused() {
    let f = Fixture::new(true);
    for name in ["nope", "../../etc", "sync; touch /tmp/pwned", "$(id)", ""] {
        let r = cli_run(&f, &RecordingInit::new(), &f.runner(), &["status", name]);
        assert_eq!(r.code, 1, "{name}");
        assert!(r.out.is_empty());
        assert!(r.err.contains("unknown tool"), "{}", r.err);
    }
}

#[test]
fn bad_repo_is_an_error_not_a_silent_fallback() {
    let f = Fixture::new(true);
    let init = RecordingInit::new();
    let runner = ProcessRunner::default();
    let opts = Opts {
        repo: Some(f.tmp.path().join("absent")),
        ..Default::default()
    };
    let (mut out, mut err) = (Vec::new(), Vec::new());
    assert_eq!(
        cli::run(
            &ctx(&f, &init, &runner),
            &opts,
            &Command::List,
            &mut out,
            &mut err
        ),
        1
    );
    assert!(String::from_utf8(err).unwrap().contains("--repo"));
}

#[test]
fn without_any_repo_the_embedded_catalog_is_listed() {
    let f = Fixture::new(true);
    let init = RecordingInit::new();
    let runner = ProcessRunner::default();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let code = cli::run(
        &ctx(&f, &init, &runner),
        &Opts::default(),
        &Command::List,
        &mut out,
        &mut err,
    );
    assert_eq!(code, 0, "{}", String::from_utf8_lossy(&err));
    let out = String::from_utf8(out).unwrap();
    assert!(out.contains("not found"), "{out}");
    assert!(out.contains("organizer"), "{out}");
}
