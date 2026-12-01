use std::fs;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Proc {
    pub pid: u32,
    pub argv: Vec<String>,
}

impl Proc {
    pub fn describe(&self) -> String {
        self.argv.join(" ")
    }
}

pub trait ProcTable {
    fn all(&self) -> Vec<Proc>;
    fn alive(&self, pid: u32) -> bool;
    /// Processes never to stop: ours and its ancestors (the interface
    /// that started us).
    fn protected(&self) -> Vec<u32>;
}

pub struct ProcFs;

fn ppid_of(pid: u32) -> Option<u32> {
    let stat = fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // "pid (name) state ppid ...": the name may contain spaces and ")".
    let after = &stat[stat.rfind(')')? + 1..];
    after.split_whitespace().nth(1)?.parse().ok()
}

impl ProcTable for ProcFs {
    fn all(&self) -> Vec<Proc> {
        let Ok(dir) = fs::read_dir("/proc") else {
            return Vec::new();
        };
        dir.flatten()
            .filter_map(|e| {
                let pid: u32 = e.file_name().to_str()?.parse().ok()?;
                let raw = fs::read(e.path().join("cmdline")).ok()?;
                let argv: Vec<String> = raw
                    .split(|b| *b == 0)
                    .filter(|a| !a.is_empty())
                    .map(|a| String::from_utf8_lossy(a).into_owned())
                    .collect();
                (!argv.is_empty()).then_some(Proc { pid, argv })
            })
            .collect()
    }

    fn alive(&self, pid: u32) -> bool {
        // A zombie (terminated, not yet reaped) is no longer alive.
        fs::read_to_string(format!("/proc/{pid}/stat"))
            .ok()
            .and_then(|s| {
                let after = s[s.rfind(')')? + 1..].trim_start().to_string();
                Some(!after.starts_with('Z'))
            })
            .unwrap_or(false)
    }

    fn protected(&self) -> Vec<u32> {
        let mut out = vec![std::process::id()];
        let mut cur = std::process::id();
        while let Some(p) = ppid_of(cur) {
            if p <= 1 || out.contains(&p) {
                break;
            }
            out.push(p);
            cur = p;
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn real_proc_table_sees_us_and_protects_our_ancestors() {
        let me = std::process::id();
        assert!(ProcFs.all().iter().any(|p| p.pid == me));
        assert!(ProcFs.alive(me));
        assert!(!ProcFs.alive(u32::MAX - 1));
        assert!(ProcFs.protected().contains(&me));
    }
}
