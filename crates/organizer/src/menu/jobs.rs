//! Controller for package searches: generations, one-slot queue and
//! freshness of the displayed result. Pure (no GTK, no thread) so it can be
//! tested; `window` delegates all decisions to it.
//!
//! Rules:
//!
//! - every keystroke / view change **invalidates** the current generation; the
//!   result of a stale generation is ignored;
//! - only one search runs at a time (`flatpak search` costs ~3 s of CPU); a
//!   request arriving meanwhile waits, and the most recent replaces the
//!   previous one;
//! - the displayed result remembers the query that produced it: as long as the
//!   field contains something else (typing in progress, delay not elapsed), it
//!   must not be installable.

use super::tree::SearchKind;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Job {
    pub gen: u64,
    pub kind: SearchKind,
    pub query: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Completion {
    /// The result matches the current generation and view: to display.
    /// Otherwise, to discard.
    pub accepted: bool,
    /// Pending search to start now (the controller already considers it
    /// running).
    pub next: Option<Job>,
}

#[derive(Debug, Default)]
pub struct SearchCtl {
    gen: u64,
    in_flight: bool,
    queued: Option<Job>,
    result_query: Option<String>,
}

impl SearchCtl {
    #[cfg(test)]
    pub fn gen(&self) -> u64 {
        self.gen
    }

    #[cfg(test)]
    pub fn in_flight(&self) -> bool {
        self.in_flight
    }

    /// New keystroke: everything started or waiting becomes stale. Returns the
    /// new generation. The displayed result stays (no flicker) but
    /// [`can_install`](Self::can_install) refuses it as soon as the field differs
    /// from its query.
    pub fn invalidate(&mut self) -> u64 {
        self.gen += 1;
        self.queued = None;
        self.gen
    }

    /// View change: like [`invalidate`](Self::invalidate), and the displayed
    /// result is forgotten.
    pub fn reset(&mut self) {
        self.invalidate();
        self.result_query = None;
    }

    pub fn clear_result(&mut self) {
        self.result_query = None;
    }

    /// The typing delay has elapsed: `Some(job)` if the thread must start now,
    /// `None` if the request is stale or queued.
    pub fn request(&mut self, job: Job) -> Option<Job> {
        if job.gen != self.gen {
            return None;
        }
        if self.in_flight {
            self.queued = Some(job);
            return None;
        }
        self.in_flight = true;
        Some(job)
    }

    /// A thread finished. `viewing` is the source of the displayed search view
    /// (`None` if elsewhere).
    pub fn complete(
        &mut self,
        gen: u64,
        kind: SearchKind,
        query: &str,
        viewing: Option<SearchKind>,
    ) -> Completion {
        self.in_flight = false;
        let accepted = gen == self.gen && viewing == Some(kind);
        if accepted {
            self.result_query = Some(query.trim().to_string());
        }
        let next = self.queued.take().filter(|j| j.gen == self.gen);
        self.in_flight = next.is_some();
        Completion { accepted, next }
    }

    /// Does the displayed result answer the field's `text`? If not (typing in
    /// progress, search not back yet), Enter must install nothing.
    pub fn can_install(&self, text: &str) -> bool {
        self.result_query.as_deref() == Some(text.trim())
    }
}

/// Single-send latch: prevents an action (install, uninstall) from going out
/// twice on two quick Enter presses.
#[derive(Debug, Default)]
pub struct Latch(bool);

impl Latch {
    pub fn acquire(&mut self) -> bool {
        !std::mem::replace(&mut self.0, true)
    }

    pub fn release(&mut self) {
        self.0 = false;
    }
}

/// Expected reply from the thread preparing an uninstall: only honoured if
/// the request is still the latest **and** the user is still on the confirm
/// screen. Otherwise (Esc before the reply) the pkexec terminal would open
/// despite the cancellation.
#[derive(Debug, Default)]
pub struct PlanGate {
    next: u64,
    pending: Option<u64>,
}

impl PlanGate {
    pub fn start(&mut self) -> u64 {
        self.next += 1;
        self.pending = Some(self.next);
        self.next
    }

    pub fn cancel(&mut self) {
        self.pending = None;
    }

    /// `true` if reply `gen` must be executed; consumes the request (a reply
    /// is used once).
    pub fn accept(&mut self, gen: u64, on_confirm_view: bool) -> bool {
        let ok = on_confirm_view && self.pending == Some(gen);
        if self.pending == Some(gen) {
            self.pending = None;
        }
        ok
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const APT: SearchKind = SearchKind::Apt;
    const FLAT: SearchKind = SearchKind::Flatpak;

    fn job(ctl: &SearchCtl, q: &str) -> Job {
        Job {
            gen: ctl.gen(),
            kind: APT,
            query: q.into(),
        }
    }

    #[test]
    fn first_request_runs_at_once_and_marks_in_flight() {
        let mut c = SearchCtl::default();
        c.invalidate();
        let j = job(&c, "vlc");
        assert_eq!(c.request(j.clone()), Some(j));
        assert!(c.in_flight());
    }

    #[test]
    fn stale_request_is_dropped() {
        let mut c = SearchCtl::default();
        c.invalidate();
        let old = job(&c, "vl");
        c.invalidate();
        assert_eq!(c.request(old), None);
        assert!(!c.in_flight());
    }

    #[test]
    fn only_the_newest_waiting_request_survives() {
        let mut c = SearchCtl::default();
        c.invalidate();
        let first = job(&c, "vl");
        assert!(c.request(first).is_some());
        c.invalidate();
        let second = job(&c, "vlc");
        assert_eq!(c.request(second), None, "waits for the 1st to finish");
        c.invalidate();
        let third = job(&c, "vlc media");
        assert_eq!(c.request(third.clone()), None);

        let done = c.complete(1, APT, "vl", Some(APT));
        assert!(!done.accepted);
        assert_eq!(done.next, Some(third));
        assert!(c.in_flight(), "the next one is already counted as running");
    }

    #[test]
    fn queued_request_is_dropped_when_the_view_is_left() {
        let mut c = SearchCtl::default();
        c.invalidate();
        assert!(c.request(job(&c, "vlc")).is_some());
        c.invalidate();
        let waiting = job(&c, "vlc2");
        c.request(waiting);
        c.reset();
        let done = c.complete(1, APT, "vlc", Some(APT));
        assert!(!done.accepted);
        assert_eq!(done.next, None);
        assert!(!c.in_flight());
    }

    #[test]
    fn result_is_accepted_only_for_current_generation_and_view() {
        let mut c = SearchCtl::default();
        c.invalidate();
        let j = job(&c, "vlc");
        c.request(j.clone());
        let mut other_view = SearchCtl::default();
        other_view.invalidate();
        other_view.request(j.clone());
        assert!(!other_view.complete(j.gen, APT, "vlc", Some(FLAT)).accepted);
        assert!(!other_view.complete(j.gen, APT, "vlc", None).accepted);
        assert!(c.complete(j.gen, APT, "vlc", Some(APT)).accepted);
    }

    #[test]
    fn stale_result_is_not_installable_while_typing() {
        let mut c = SearchCtl::default();
        c.invalidate();
        let j = job(&c, "vlc");
        c.request(j.clone());
        assert!(!c.can_install("vlc"), "nothing until something came back");
        c.complete(j.gen, APT, "vlc", Some(APT));
        assert!(c.can_install("vlc"));
        assert!(c.can_install("  vlc "), "edge spaces ignored");

        // Next keystroke, delay not elapsed: the old result is displayed but Enter
        // must not install it.
        c.invalidate();
        assert!(!c.can_install("vlcx"));
        assert!(!c.can_install("vl"));
        assert!(c.can_install("vlc"));

        let j2 = job(&c, "vlcx");
        c.request(j2.clone());
        c.complete(j2.gen, APT, "vlcx", Some(APT));
        assert!(c.can_install("vlcx"));
        assert!(!c.can_install("vlc"));
    }

    #[test]
    fn leaving_the_search_forgets_the_result() {
        let mut c = SearchCtl::default();
        c.invalidate();
        let j = job(&c, "vlc");
        c.request(j.clone());
        c.complete(j.gen, APT, "vlc", Some(APT));
        c.reset();
        assert!(!c.can_install("vlc"));

        let j = job(&c, "vlc");
        c.request(j.clone());
        c.complete(j.gen, APT, "vlc", Some(APT));
        c.clear_result();
        assert!(!c.can_install("vlc"));
    }

    #[test]
    fn latch_lets_exactly_one_action_through() {
        let mut l = Latch::default();
        assert!(l.acquire());
        assert!(!l.acquire(), "second Enter: refused");
        l.release();
        assert!(l.acquire(), "rearmed after a failure");
    }

    #[test]
    fn plan_reply_after_cancel_is_ignored_and_the_latch_can_be_retaken() {
        let mut gate = PlanGate::default();
        let mut latch = Latch::default();
        assert!(latch.acquire());
        let gen = gate.start();
        gate.cancel();
        latch.release();
        assert!(!gate.accept(gen, true), "late reply ignored");
        assert!(latch.acquire(), "a later uninstall starts again");
        let gen2 = gate.start();
        assert!(!gate.accept(gen2, false), "view left");
        let gen3 = gate.start();
        assert!(gate.accept(gen3, true));
        assert!(!gate.accept(gen3, true), "single execution");
        let a = gate.start();
        let b = gate.start();
        assert!(!gate.accept(a, true));
        assert!(gate.accept(b, true));
    }
}
