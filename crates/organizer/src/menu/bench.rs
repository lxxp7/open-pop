//! Startup measurements, enabled by `ORGANIZER_MENU_BENCH=<ms>`.
//!
//! Without that variable this module does nothing (no signal connected, no
//! timer). With it: on the window's first paint it prints elapsed time, memory
//! (RSS, peak) and CPU time to stderr, then leaves the window idle for `<ms>`
//! milliseconds, prints again and quits. The CPU difference between the two
//! lines is the idle cost.

use gtk::glib;
use gtk::prelude::*;
use std::cell::Cell;
use std::rc::Rc;
use std::time::{Instant, SystemTime, UNIX_EPOCH};

thread_local! {
    /// The application grid is built (the `--menu` window has no grid: it never
    /// arms this and is measured on `first_paint`).
    static GRID_BUILT: Cell<bool> = const { Cell::new(false) };
}

/// Signals that the grid was just built: the next paint is measured as
/// `grid_paint`.
pub fn grid_built() {
    GRID_BUILT.with(|g| g.set(true));
}

/// Hooks up the measurements if `ORGANIZER_MENU_BENCH` is set.
///
/// `grid`: grid mode. Idle time is then counted from the first paint following
/// [`grid_built`] (`grid_paint`) rather than the window's first paint
/// (`first_paint`), so a grid filled after the fact still counts.
pub fn install(window: &gtk::ApplicationWindow, start: Instant, grid: bool) {
    let Some(idle_ms) = std::env::var("ORGANIZER_MENU_BENCH")
        .ok()
        .and_then(|v| v.parse::<u64>().ok())
    else {
        return;
    };
    window.connect_map(move |w| {
        let Some(clock) = w.frame_clock() else { return };
        let painted = Rc::new(Cell::new(false));
        let done = Rc::new(Cell::new(false));
        let w = w.clone();
        clock.connect_after_paint(move |_| {
            if !painted.replace(true) {
                report("first_paint", start);
                if !grid {
                    done.set(true);
                    arm_end(&w, start, idle_ms);
                    return;
                }
            }
            if grid && !done.get() && GRID_BUILT.with(Cell::get) {
                done.set(true);
                report("grid_paint", start);
                arm_end(&w, start, idle_ms);
            }
        });
    });
}

fn arm_end(w: &gtk::ApplicationWindow, start: Instant, idle_ms: u64) {
    let w = w.clone();
    glib::timeout_add_local_once(std::time::Duration::from_millis(idle_ms), move || {
        report("end", start);
        if let Some(app) = w.application() {
            app.quit();
        }
    });
}

fn status_kb(status: &str, key: &str) -> u64 {
    status
        .lines()
        .find_map(|l| l.strip_prefix(key))
        .and_then(|v| v.trim_start_matches(':').split_whitespace().next())
        .and_then(|v| v.parse().ok())
        .unwrap_or(0)
}

fn cpu_ticks(stat: &str) -> u64 {
    // The process name (field 2) may contain spaces: resume after the last
    // parenthesis. What remains is state(3) ppid(4) ... utime(14).
    let Some(rest) = stat.rsplit_once(')').map(|(_, r)| r) else {
        return 0;
    };
    let f: Vec<&str> = rest.split_whitespace().collect();
    let get = |i: usize| f.get(i).and_then(|v| v.parse::<u64>().ok()).unwrap_or(0);
    get(11) + get(12)
}

fn report(tag: &str, start: Instant) {
    let status = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let stat = std::fs::read_to_string("/proc/self/stat").unwrap_or_default();
    let epoch_ns = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    eprintln!(
        "[menu-bench] {tag} elapsed_ms={} epoch_ns={epoch_ns} rss_kb={} hwm_kb={} cpu_ticks={}",
        start.elapsed().as_millis(),
        status_kb(&status, "VmRSS"),
        status_kb(&status, "VmHWM"),
        cpu_ticks(&stat),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_proc_status_lines() {
        let s = "Name:\tx\nVmHWM:\t  4321 kB\nVmRSS:\t  1234 kB\n";
        assert_eq!(status_kb(s, "VmRSS"), 1234);
        assert_eq!(status_kb(s, "VmHWM"), 4321);
        assert_eq!(status_kb(s, "VmAbsent"), 0);
    }

    #[test]
    fn parses_cpu_ticks_even_with_spaces_in_the_name() {
        // fields 3..: state ppid pgrp session tty tpgid flags minflt cminflt
        // majflt cmajflt utime stime
        let stat = "123 (cosmic app (x)) S 1 2 3 4 5 6 7 8 9 10 111 222 0 0";
        assert_eq!(cpu_ticks(stat), 333);
    }
}
