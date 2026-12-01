//! Subprocess execution with timeout and full capture. Streams are read by two dedicated threads so
//! a chatty child cannot block on a full pipe. No panic on I/O errors.

use std::io::{self, Read};
use std::os::unix::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

#[derive(Debug, Clone)]
pub struct Output {
    pub code: Option<i32>,
    pub timed_out: bool,
    pub stdout: String,
    pub stderr: String,
}

impl Output {
    pub fn ok(&self) -> bool {
        !self.timed_out && self.code == Some(0)
    }

    /// Most useful error message: `stderr`, else `stdout`, else a generic text.
    pub fn error_message(&self) -> String {
        if self.timed_out {
            return "timed out".to_string();
        }
        let e = self.stderr.trim();
        if !e.is_empty() {
            return e.to_string();
        }
        let o = self.stdout.trim();
        if !o.is_empty() {
            return o.to_string();
        }
        "failed".to_string()
    }
}

/// Spawns `command` with stdin/stdout/stderr on `/dev/null` and in its own process group, so a
/// terminal signal aimed at the caller's group does not reach it. The child is not waited on.
pub fn spawn_detached(command: &mut Command) -> io::Result<Child> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
}

/// `stdin` is closed. An error is only returned if the process could not
/// be started (missing binary, permissions): a process that fails returns
/// an [`Output`] with a non-zero `code`.
pub fn run(program: &str, args: &[&str], timeout: Duration) -> io::Result<Output> {
    let mut child = Command::new(program)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;

    let mut stdout_pipe = child
        .stdout
        .take()
        .ok_or_else(|| io::Error::other("tube stdout indisponible"))?;
    let mut stderr_pipe = child
        .stderr
        .take()
        .ok_or_else(|| io::Error::other("tube stderr indisponible"))?;

    let out_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stdout_pipe.read_to_end(&mut buf);
        buf
    });
    let err_reader = std::thread::spawn(move || {
        let mut buf = Vec::new();
        let _ = stderr_pipe.read_to_end(&mut buf);
        buf
    });

    let start = Instant::now();
    let mut timed_out = false;
    let status = loop {
        match child.try_wait()? {
            Some(status) => break Some(status),
            None => {
                if start.elapsed() >= timeout {
                    let _ = child.kill();
                    let _ = child.wait();
                    timed_out = true;
                    break None;
                }
                std::thread::sleep(Duration::from_millis(15));
            }
        }
    };

    let stdout = out_reader.join().unwrap_or_default();
    let stderr = err_reader.join().unwrap_or_default();

    Ok(Output {
        code: status.and_then(|s| s.code()),
        timed_out,
        stdout: String::from_utf8_lossy(&stdout).into_owned(),
        stderr: String::from_utf8_lossy(&stderr).into_owned(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spawn_detached_has_null_stdio_and_exits() {
        let mut child = spawn_detached(Command::new("sh").args(["-c", "exit 3"])).unwrap();
        assert!(child.stdin.is_none() && child.stdout.is_none() && child.stderr.is_none());
        assert_eq!(child.wait().unwrap().code(), Some(3));
    }

    #[test]
    fn captures_stdout_and_code() {
        let o = run("printf", &["ab%s", "cd"], Duration::from_secs(5)).unwrap();
        assert!(o.ok());
        assert_eq!(o.stdout, "abcd");
    }

    #[test]
    fn non_zero_exit_is_not_an_error() {
        let o = run("false", &[], Duration::from_secs(5)).unwrap();
        assert!(!o.ok());
        assert_eq!(o.code, Some(1));
    }

    #[test]
    fn missing_binary_is_err() {
        assert!(run(
            "definitely-not-a-real-binary-xyz",
            &[],
            Duration::from_secs(5)
        )
        .is_err());
    }

    #[test]
    fn kills_after_timeout() {
        let start = Instant::now();
        let o = run("sleep", &["10"], Duration::from_millis(200)).unwrap();
        assert!(o.timed_out);
        assert!(start.elapsed() < Duration::from_secs(3));
    }

    #[test]
    fn reads_large_output_without_deadlock() {
        // ~1 MiB on stdout: well beyond the kernel pipe (64 KiB).
        let o = run("seq", &["1", "200000"], Duration::from_secs(10)).unwrap();
        assert!(o.ok());
        assert!(o.stdout.len() > 1_000_000);
    }
}
