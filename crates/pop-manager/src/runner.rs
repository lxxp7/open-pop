use serde::Serialize;
use std::io::{self, BufRead, BufReader};
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// A command to run: program + separate arguments, working directory and
/// added environment variables. Nothing is interpolated or passed to a shell.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Cmd {
    pub argv: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cwd: Option<PathBuf>,
    pub env: Vec<(String, String)>,
}

impl Cmd {
    pub fn display(&self) -> String {
        let mut parts: Vec<String> = self
            .env
            .iter()
            .map(|(k, v)| format!("{k}={}", quote(v)))
            .collect();
        parts.extend(self.argv.iter().map(|a| quote(a)));
        parts.join(" ")
    }
}

fn quote(s: &str) -> String {
    let plain = !s.is_empty()
        && s.chars().all(|c| {
            c.is_ascii_alphanumeric() || matches!(c, '/' | '.' | '_' | '-' | '+' | '=' | ':' | ',')
        });
    if plain {
        s.to_string()
    } else {
        format!("'{}'", s.replace('\'', r"'\''"))
    }
}

pub trait Runner {
    fn run(&self, cmd: &Cmd, on_line: &mut dyn FnMut(&str)) -> io::Result<i32>;
}

/// Real runner. `env` is added to the inherited environment, before the variables
/// of each [`Cmd`] (tests use it to isolate `HOME` and
/// `PATH` without touching the process environment).
#[derive(Default)]
pub struct ProcessRunner {
    env: Vec<(String, String)>,
    /// Inherited variables not to pass on (for example the renderer
    /// a graphical interface forced on its own window).
    unset: Vec<String>,
}

impl ProcessRunner {
    pub fn with_env(env: Vec<(String, String)>) -> ProcessRunner {
        ProcessRunner {
            env,
            unset: Vec::new(),
        }
    }

    pub fn without(mut self, vars: &[&str]) -> ProcessRunner {
        self.unset = vars.iter().map(|v| v.to_string()).collect();
        self
    }
}

impl Runner for ProcessRunner {
    fn run(&self, cmd: &Cmd, on_line: &mut dyn FnMut(&str)) -> io::Result<i32> {
        let (program, args) = cmd
            .argv
            .split_first()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "empty command"))?;
        let mut c = Command::new(program);
        c.args(args).stdin(Stdio::null());
        if let Some(d) = &cmd.cwd {
            c.current_dir(d);
        }
        for k in &self.unset {
            c.env_remove(k);
        }
        for (k, v) in self.env.iter().chain(&cmd.env) {
            c.env(k, v);
        }
        // A single pipe for stdout and stderr: line order is preserved.
        let (reader, writer) = io::pipe()?;
        c.stdout(writer.try_clone()?).stderr(writer);
        let mut child = c.spawn()?;
        drop(c); // close our copies of the write end
        for line in BufReader::new(reader).split(b'\n') {
            let line = line?;
            on_line(String::from_utf8_lossy(&line).trim_end_matches('\r'));
        }
        Ok(child.wait()?.code().unwrap_or(-1))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cmd(argv: &[&str]) -> Cmd {
        Cmd {
            argv: argv.iter().map(|s| s.to_string()).collect(),
            cwd: None,
            env: vec![],
        }
    }

    #[test]
    fn streams_merged_output_and_exit_code() {
        let mut lines = Vec::new();
        let code = ProcessRunner::default()
            .run(
                &cmd(&["sh", "-c", "echo out; echo err >&2; exit 3"]),
                &mut |l| lines.push(l.to_string()),
            )
            .unwrap();
        assert_eq!(code, 3);
        assert_eq!(lines, ["out", "err"]);
    }

    #[test]
    fn env_and_cwd_are_applied_without_shell_interpolation() {
        let tmp = tempfile::tempdir().unwrap();
        let mut c = cmd(&["sh", "-c", r#"printf '%s|%s' "$X" "$(pwd)""#]);
        c.cwd = Some(tmp.path().to_path_buf());
        c.env = vec![("X".into(), "$(echo pwned); `id`".into())];
        let mut out = String::new();
        ProcessRunner::default()
            .run(&c, &mut |l| out.push_str(l))
            .unwrap();
        assert!(out.starts_with("$(echo pwned); `id`|"), "{out}");
    }

    #[test]
    fn unset_variables_are_not_inherited() {
        std::env::set_var("POP_MANAGER_TEST_LEAK", "oui");
        let c = cmd(&[
            "sh",
            "-c",
            r#"printf '%s' "${POP_MANAGER_TEST_LEAK-missing}""#,
        ]);
        let run = |r: ProcessRunner| {
            let mut out = String::new();
            r.run(&c, &mut |l| out.push_str(l)).unwrap();
            out
        };
        assert_eq!(run(ProcessRunner::default()), "oui");
        assert_eq!(
            run(ProcessRunner::default().without(&["POP_MANAGER_TEST_LEAK"])),
            "missing"
        );
    }

    #[test]
    fn missing_program_is_an_error() {
        assert!(ProcessRunner::default()
            .run(&cmd(&["definitely-not-a-program-xyz"]), &mut |_| {})
            .is_err());
        assert!(ProcessRunner::default()
            .run(&cmd(&[]), &mut |_| {})
            .is_err());
    }

    #[test]
    fn display_quotes_only_when_needed() {
        let mut c = cmd(&["bash", "/a b/install.sh", "it's"]);
        c.env = vec![("T_BIN".into(), "/x/y".into())];
        assert_eq!(c.display(), r"T_BIN=/x/y bash '/a b/install.sh' 'it'\''s'");
    }
}
