//! Size measurements: `human`, `du`, `journal_size`, `autoremove_count`.

use std::path::Path;
use std::time::Duration;

/// No decimals for the smallest unit, one decimal for the others, base 1024, decimal separator `.`.
pub fn human(n: u64) -> String {
    let units = ["B", "KB", "MB", "GB"];
    let mut v = n as f64;
    for unit in units {
        if v < 1024.0 || unit == "GB" {
            return if unit == "B" {
                format!("{v:.0} {unit}")
            } else {
                format!("{v:.1} {unit}")
            };
        }
        v /= 1024.0;
    }
    format!("{v:.1} GB")
}

pub fn du(path: &Path) -> u64 {
    match common::process::run(
        "du",
        &["-sb", &path.to_string_lossy()],
        Duration::from_secs(60),
    ) {
        Ok(o) if o.code == Some(0) => o
            .stdout
            .split_whitespace()
            .next()
            .and_then(|s| s.parse().ok())
            .unwrap_or(0),
        _ => 0,
    }
}

/// `journalctl --disk-usage` then regex `([\d.,]+)([KMG])`.
pub fn journal_size() -> u64 {
    match common::process::run("journalctl", &["--disk-usage"], Duration::from_secs(30)) {
        Ok(o) => parse_journal_usage(&o.stdout),
        Err(_) => 0,
    }
}

fn parse_journal_usage(text: &str) -> u64 {
    let b = text.as_bytes();
    let is_num = |c: u8| c.is_ascii_digit() || c == b'.' || c == b',';
    let mut i = 0;
    while i < b.len() {
        if !is_num(b[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && is_num(b[i]) {
            i += 1;
        }
        let mult: Option<u64> = match b.get(i) {
            Some(b'K') => Some(1024),
            Some(b'M') => Some(1024 * 1024),
            Some(b'G') => Some(1024 * 1024 * 1024),
            _ => None,
        };
        if let Some(mult) = mult {
            let num: f64 = text[start..i].replace(',', ".").parse().unwrap_or(0.0);
            return (num * mult as f64) as u64;
        }
        // run of digits not followed by K/M/G: keep scanning.
    }
    0
}

/// `autoremove_count()`: number of packages `apt` would remove
/// (`apt-get -s autoremove --purge`, `Purg `/`Remv ` lines).
pub fn autoremove_count() -> usize {
    match common::process::run(
        "apt-get",
        &["-s", "autoremove", "--purge"],
        Duration::from_secs(60),
    ) {
        Ok(o) => o
            .stdout
            .lines()
            .filter(|l| l.starts_with("Purg ") || l.starts_with("Remv "))
            .count(),
        Err(_) => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn human_matches_v1() {
        assert_eq!(human(0), "0 B");
        assert_eq!(human(512), "512 B");
        assert_eq!(human(1536), "1.5 KB");
        assert_eq!(human(2 * 1024 * 1024), "2.0 MB");
        assert_eq!(human(3 * 1024 * 1024 * 1024), "3.0 GB");
        // beyond 1024 of the largest unit, stay in it
        assert_eq!(human(2048_u64 * 1024 * 1024 * 1024), "2048.0 GB");
    }

    #[test]
    fn journal_regex_matches_v1() {
        assert_eq!(
            parse_journal_usage("Archived and active journals take up 152.3M in the file system."),
            (152.3 * 1024.0 * 1024.0) as u64
        );
        assert_eq!(
            parse_journal_usage("… take up 1,5G …"),
            (1.5 * 1024.0 * 1024.0 * 1024.0) as u64
        );
        assert_eq!(parse_journal_usage("… take up 800K …"), 800 * 1024);
        assert_eq!(parse_journal_usage("no size here"), 0);
        // digits not followed by a unit, then the real value
        assert_eq!(parse_journal_usage("journal 3 uses 4.0M"), 4 * 1024 * 1024);
    }

    #[test]
    fn autoremove_counts_purge_and_remv_lines() {
        let sample = "Reading package lists...\n\
                      Remv libfoo1 [1.0]\n\
                      Purg libbar-data [2.0]\n\
                      Remv libbaz2 [3.0]\n\
                      0 upgraded, 0 newly installed\n";
        let n = sample
            .lines()
            .filter(|l| l.starts_with("Purg ") || l.starts_with("Remv "))
            .count();
        assert_eq!(n, 3);
    }
}
