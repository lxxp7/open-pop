//! Memory measured in **PSS** (`/proc/<pid>/smaps_rollup`), not RSS: RSS counts shared libraries several
//! times and would inflate each line. `service_memory` queries `systemd` on the **system** bus (`mysql`,
//! `com.system76.*`… are system units).

use std::time::Duration;

const TIMEOUT: Duration = Duration::from_secs(5);

/// First PID whose command line matches `^(/usr/bin/)?{pattern}$` (regex passed as is to `pgrep -f`).
fn first_pid(pattern: &str) -> Option<String> {
    let regex = format!("^(/usr/bin/)?{pattern}$");
    let out = common::process::run("pgrep", &["-f", &regex], TIMEOUT).ok()?;
    out.stdout.split_whitespace().next().map(str::to_string)
}

pub fn pss_of(pattern: &str) -> u64 {
    let Some(pid) = first_pid(pattern) else {
        return 0;
    };
    let path = format!("/proc/{pid}/smaps_rollup");
    let Ok(text) = std::fs::read_to_string(&path) else {
        return 0;
    };
    for line in text.lines() {
        // Line "Pss:            12345 kB".
        if let Some(rest) = line.strip_prefix("Pss:") {
            return rest
                .split_whitespace()
                .next()
                .and_then(|n| n.parse().ok())
                .unwrap_or(0);
        }
    }
    0
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Service {
    pub kb: u64,
    pub state: String,
}

/// `(KB, state)` of a service: `systemctl show -p MemoryCurrent` + `systemctl is-enabled`.
pub fn service_memory(unit: &str) -> Service {
    let mem = common::process::run(
        "systemctl",
        &["show", unit, "-p", "MemoryCurrent", "--value"],
        TIMEOUT,
    );
    let enabled = common::process::run("systemctl", &["is-enabled", unit], TIMEOUT);

    let kb = mem
        .ok()
        .map(|o| o.stdout.trim().to_string())
        .filter(|raw| raw.chars().all(|c| c.is_ascii_digit()) && !raw.is_empty())
        .and_then(|raw| raw.parse::<u64>().ok())
        .map(|bytes| bytes / 1024)
        .unwrap_or(0);

    let state = enabled
        .ok()
        .map(|o| o.stdout.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "?".to_string());

    Service { kb, state }
}

/// `"—"` if `kb <= 0`, else the rounded size in megabytes.
pub fn human(kb: u64) -> String {
    if kb == 0 {
        "—".to_string()
    } else {
        format!("{:.0} MB", kb as f64 / 1024.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn human_rounds_like_v1() {
        assert_eq!(human(0), "—");
        assert_eq!(human(1024), "1 MB");
        assert_eq!(human(1536), "2 MB"); // 1.5 -> arrondi
        assert_eq!(human(82_000), "80 MB");
    }

    #[test]
    fn pss_of_unknown_process_is_zero() {
        assert_eq!(pss_of("definitely-not-running-xyz-123"), 0);
    }
}
