
use super::*;

#[test]
fn jobs_run_one_after_the_other() {
    let mut q = JobQueue::new();
    assert_eq!(q.submit("a"), Some("a"));
    assert_eq!(q.submit("b"), None);
    assert_eq!(q.submit("c"), None);
    assert!(q.running);
    // "a" finishes: "b" takes over, then "c", then the queue empties.
    assert_eq!(q.finish(), Some("b"));
    assert_eq!(q.finish(), Some("c"));
    assert!(q.running);
    assert_eq!(q.finish(), None);
    assert!(!q.running);
    // Empty queue: the next one starts immediately.
    assert_eq!(q.submit("d"), Some("d"));
}

#[test]
fn an_update_in_progress_counts_as_an_active_job() {
    // Dedicated test thread: `thread_local`s are private to this test.
    assert!(!jobs_active());
    UPDATING.with(|u| u.set(true));
    assert!(jobs_active(), "blocks Quit, the idle shutdown, the restart");
    UPDATING.with(|u| u.set(false));
    assert!(!jobs_active());
    JOBS.with(|q| q.borrow_mut().running = true);
    assert!(jobs_active());
    JOBS.with(|q| q.borrow_mut().running = false);
}

#[test]
fn single_instance_lookup_finds_only_open_windows() {
    // `Some(true)`: open; `Some(false)`: still referenced but hidden.
    let open = |w: &Option<bool>| w.filter(|visible| *visible).map(|_| "win");
    let mut map: HashMap<String, Option<bool>> = HashMap::new();
    assert_eq!(open_entry(&map, "a", open), None, "nothing registered");
    map.insert("a".into(), Some(true));
    map.insert("hidden".into(), Some(false));
    map.insert("gone".into(), None);
    assert_eq!(open_entry(&map, "a", open), Some("win"));
    assert_eq!(open_entry(&map, "hidden", open), None);
    assert_eq!(open_entry(&map, "gone", open), None);
    // One key does not shadow another.
    assert_eq!(open_entry(&map, "b", open), None);
}

#[test]
fn forget_drops_the_registered_window_so_the_operation_can_restart() {
    let empty = glib::WeakRef::<gtk::Window>::new();
    SINGLE.with(|m| m.borrow_mut().insert("k".into(), empty));
    assert!(SINGLE.with(|m| m.borrow().contains_key("k")));
    forget("k");
    assert!(!SINGLE.with(|m| m.borrow().contains_key("k")));
    forget("k"); // no effect the second time
                 // A released window is not "open".
    assert!(!present_existing("never-registered"));
}
