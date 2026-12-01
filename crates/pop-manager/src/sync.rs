//! No copy other than the manager's clone is force-realigned:
//! a development repository (`--repo`, the binary's tree)
//! is neither fetched nor reset ([`is_managed`]).

use crate::paths::Paths;
use crate::repo::{is_repo, Repo};
use crate::runner::{Cmd, Runner};
use std::io;
use std::path::Path;

pub const REPO_SLUG: &str = "OWNER/open-pop";
pub const BRANCH: &str = "main";

pub fn is_managed(repo: &Repo, paths: &Paths) -> bool {
    (repo.root == paths.repo() || repo.root == paths.legacy_repo())
        && repo.root.join(".git").exists()
}

/// Git command in `dir`. Predictable messages (`LC_ALL=C`), no question
/// asked on the terminal, and a stalled transfer is aborted.
fn git(dir: &Path, args: &[&str]) -> Cmd {
    let mut argv = vec!["git".to_string()];
    argv.extend(args.iter().map(|a| a.to_string()));
    Cmd {
        argv,
        cwd: Some(dir.to_path_buf()),
        env: [
            ("LC_ALL", "C"),
            ("GIT_TERMINAL_PROMPT", "0"),
            ("GIT_HTTP_LOW_SPEED_LIMIT", "1000"),
            ("GIT_HTTP_LOW_SPEED_TIME", "60"),
        ]
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect(),
    }
}

fn plain(argv: &[&str]) -> Cmd {
    Cmd {
        argv: argv.iter().map(|a| a.to_string()).collect(),
        cwd: None,
        env: Vec::new(),
    }
}

struct Ran {
    code: Option<i32>,
    lines: Vec<String>,
}

impl Ran {
    fn ok(&self) -> bool {
        self.code == Some(0)
    }

    fn reason(&self) -> String {
        self.lines
            .iter()
            .rev()
            .find(|l| !l.trim().is_empty())
            .cloned()
            .unwrap_or_else(|| "failure".to_string())
    }
}

fn run(runner: &dyn Runner, cmd: &Cmd, log: &mut dyn FnMut(&str)) -> Ran {
    let mut lines = Vec::new();
    let code = runner.run(cmd, &mut |l| {
        log(&format!("{l}\n"));
        lines.push(l.to_string());
    });
    match code {
        Ok(code) => Ran {
            code: Some(code),
            lines,
        },
        Err(e) => {
            let program = cmd.argv.first().map_or("command", String::as_str);
            let msg = if e.kind() == io::ErrorKind::NotFound {
                format!("\"{program}\" not found on this system")
            } else {
                format!("{program}: {e}")
            };
            log(&format!("!! {msg}\n"));
            Ran {
                code: None,
                lines: vec![msg],
            }
        }
    }
}

/// Aligns the copy on `origin/<branch>`: fast-forward, otherwise (diverged
/// copy) reset. `Err`: the copy could not be aligned.
fn align(runner: &dyn Runner, dir: &Path, log: &mut dyn FnMut(&str)) -> Result<(), String> {
    let merge = run(
        runner,
        &git(dir, &["merge", "--ff-only", &format!("origin/{BRANCH}")]),
        log,
    );
    if merge.ok() {
        return Ok(());
    }
    log("Realigning with the remote version…\n");
    let reset = run(
        runner,
        &git(dir, &["reset", "--hard", &format!("origin/{BRANCH}")]),
        log,
    );
    if reset.ok() {
        Ok(())
    } else {
        Err(reset.reason())
    }
}

pub fn refresh(
    runner: &dyn Runner,
    repo: &Repo,
    log: &mut dyn FnMut(&str),
) -> Result<usize, String> {
    let fetch = run(runner, &git(&repo.root, &["fetch", "origin", BRANCH]), log);
    if !fetch.ok() {
        return Err(fetch.reason());
    }
    let count = run(
        runner,
        &git(
            &repo.root,
            &["rev-list", "--count", &format!("HEAD..origin/{BRANCH}")],
        ),
        &mut |_| {},
    );
    let behind = count
        .lines
        .iter()
        .find_map(|l| l.trim().parse::<usize>().ok())
        .unwrap_or(0);
    if behind > 0 {
        align(runner, &repo.root, log)?;
    }
    Ok(behind)
}

pub fn pull(runner: &dyn Runner, repo: &Repo, log: &mut dyn FnMut(&str)) -> Result<(), String> {
    let pull = run(
        runner,
        &git(&repo.root, &["pull", "--ff-only", "origin", BRANCH]),
        log,
    );
    if pull.ok() {
        return Ok(());
    }
    let fetch = run(runner, &git(&repo.root, &["fetch", "origin", BRANCH]), log);
    if !fetch.ok() {
        return Err(fetch.reason());
    }
    align(runner, &repo.root, log)
}

pub fn clone_repo(
    runner: &dyn Runner,
    paths: &Paths,
    log: &mut dyn FnMut(&str),
) -> Result<(), String> {
    let dst = paths.repo();
    if is_repo(&dst) {
        log("The repository is already cloned.\n");
        return Ok(());
    }
    let auth = run(runner, &plain(&["gh", "auth", "status"]), log);
    match auth.code {
        None => return Err("GitHub CLI missing: sudo apt install gh".to_string()),
        Some(0) => {}
        Some(_) => return Err("not authenticated: run \"gh auth login\"".to_string()),
    }
    if let Some(parent) = dst.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    log(&format!("Clonage de {REPO_SLUG}…\n"));
    let dst_arg = dst.display().to_string();
    let clone = run(
        runner,
        &plain(&["gh", "repo", "clone", REPO_SLUG, &dst_arg]),
        log,
    );
    if clone.ok() && is_repo(&dst) {
        Ok(())
    } else {
        Err(clone.reason())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;

    #[derive(Default)]
    struct Script {
        replies: Vec<(&'static str, i32, &'static str)>,
        ran: RefCell<Vec<String>>,
    }

    impl Runner for Script {
        fn run(&self, cmd: &Cmd, on_line: &mut dyn FnMut(&str)) -> io::Result<i32> {
            let line = cmd.argv.join(" ");
            self.ran.borrow_mut().push(line.clone());
            for (prefix, code, out) in &self.replies {
                if line.starts_with(prefix) {
                    out.lines().for_each(&mut *on_line);
                    return Ok(*code);
                }
            }
            Err(io::Error::from(io::ErrorKind::NotFound))
        }
    }

    fn repo() -> (tempfile::TempDir, Repo, Paths) {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::new(tmp.path());
        let root = paths.repo();
        std::fs::create_dir_all(root.join("apps")).unwrap();
        std::fs::create_dir_all(root.join(".git")).unwrap();
        std::fs::write(root.join("manifest.json"), "{}").unwrap();
        (tmp, Repo::at(root).unwrap(), paths)
    }

    #[test]
    fn only_the_managed_clone_is_ever_touched() {
        let (tmp, repo, paths) = repo();
        assert!(is_managed(&repo, &paths));
        let other = Paths::new(tmp.path().join("ailleurs"));
        assert!(!is_managed(&repo, &other));
        std::fs::remove_dir_all(repo.root.join(".git")).unwrap();
        assert!(!is_managed(&repo, &paths), "no .git: not a clone");
    }

    #[test]
    fn refresh_merges_only_when_behind() {
        let (_t, repo, _) = repo();
        let up_to_date = Script {
            replies: vec![("git fetch", 0, ""), ("git rev-list", 0, "0")],
            ..Script::default()
        };
        assert_eq!(refresh(&up_to_date, &repo, &mut |_| {}), Ok(0));
        assert_eq!(up_to_date.ran.borrow().len(), 2, "neither merge nor reset");

        let behind = Script {
            replies: vec![
                ("git fetch", 0, ""),
                ("git rev-list", 0, "3"),
                ("git merge", 0, "Fast-forward"),
            ],
            ..Script::default()
        };
        assert_eq!(refresh(&behind, &repo, &mut |_| {}), Ok(3));
        assert_eq!(
            behind.ran.borrow().last().unwrap(),
            "git merge --ff-only origin/main"
        );
    }

    #[test]
    fn a_diverged_copy_is_realigned() {
        let (_t, repo, _) = repo();
        let s = Script {
            replies: vec![
                ("git fetch", 0, ""),
                ("git rev-list", 0, "2"),
                ("git merge", 1, "fatal: Not possible to fast-forward"),
                ("git reset", 0, "HEAD is now at abc"),
            ],
            ..Script::default()
        };
        let mut log = String::new();
        assert_eq!(refresh(&s, &repo, &mut |l| log.push_str(l)), Ok(2));
        assert!(log.contains("Realigning"), "{log}");
        assert_eq!(
            s.ran.borrow().last().unwrap(),
            "git reset --hard origin/main"
        );
    }

    #[test]
    fn an_unreachable_remote_is_an_error_not_a_reset() {
        let (_t, repo, _) = repo();
        let s = Script {
            replies: vec![("git fetch", 128, "fatal: unable to access")],
            ..Script::default()
        };
        assert_eq!(
            refresh(&s, &repo, &mut |_| {}),
            Err("fatal: unable to access".to_string())
        );
        assert_eq!(s.ran.borrow().len(), 1, "nothing else was attempted");
        assert!(pull(&s, &repo, &mut |_| {}).is_err());
        assert!(!s.ran.borrow().iter().any(|c| c.starts_with("git reset")));
    }

    #[test]
    fn pull_falls_back_to_a_reset_on_divergence() {
        let (_t, repo, _) = repo();
        let s = Script {
            replies: vec![
                ("git pull", 1, "fatal: Not possible to fast-forward"),
                ("git fetch", 0, ""),
                ("git merge", 1, "no"),
                ("git reset", 0, "ok"),
            ],
            ..Script::default()
        };
        assert_eq!(pull(&s, &repo, &mut |_| {}), Ok(()));
        let ran = s.ran.borrow();
        assert_eq!(ran[0], "git pull --ff-only origin main");
        assert!(ran.contains(&"git reset --hard origin/main".to_string()));
    }

    #[test]
    fn git_commands_are_quiet_and_never_prompt() {
        let c = git(Path::new("/r"), &["fetch"]);
        assert_eq!(c.cwd.as_deref(), Some(Path::new("/r")));
        let has = |k: &str, v: &str| c.env.iter().any(|(a, b)| a == k && b == v);
        assert!(has("LC_ALL", "C") && has("GIT_TERMINAL_PROMPT", "0"));
    }

    #[test]
    fn cloning_needs_gh_and_an_authenticated_session() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::new(tmp.path());
        let none = Script::default();
        assert_eq!(
            clone_repo(&none, &paths, &mut |_| {}),
            Err("GitHub CLI missing: sudo apt install gh".to_string())
        );
        let denied = Script {
            replies: vec![("gh auth status", 1, "You are not logged in")],
            ..Script::default()
        };
        let e = clone_repo(&denied, &paths, &mut |_| {}).unwrap_err();
        assert!(e.contains("gh auth login"), "{e}");
        assert!(!denied.ran.borrow().iter().any(|c| c.contains("clone")));
    }

    #[test]
    fn cloning_targets_the_managed_location_and_is_idempotent() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::new(tmp.path());
        let s = Script {
            replies: vec![("gh auth status", 0, "ok"), ("gh repo clone", 0, "")],
            ..Script::default()
        };
        assert!(clone_repo(&s, &paths, &mut |_| {}).is_err());
        assert_eq!(
            s.ran.borrow().last().unwrap(),
            &format!("gh repo clone {REPO_SLUG} {}", paths.repo().display())
        );
        let (_t, _repo, paths) = repo();
        let again = Script::default();
        assert_eq!(clone_repo(&again, &paths, &mut |_| {}), Ok(()));
        assert!(again.ran.borrow().is_empty());
    }
}
