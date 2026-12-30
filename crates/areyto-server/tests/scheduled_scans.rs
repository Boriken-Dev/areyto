//! A library is scanned again by itself once its time has passed: by the node that leads, never as the server starts,
//! and never where that was turned off.

extern crate alloc;

mod support;

use alloc::sync::Arc;
use core::sync::atomic::{AtomicI64, Ordering};
use core::time::Duration;
use std::time::Instant;

use areyto_server::node::family;
use areyto_server::schedule::scan_due;
use support::Lab;

const DAY: i64 = 24 * 60 * 60;

/// A lab with one capture scanned, on a clock the test moves, whose node leads.
fn lab(name: &str) -> (Lab, Arc<AtomicI64>) {
    let lab = Lab::empty(name);
    let clock = Arc::new(AtomicI64::new(lab.node.now()));
    let read = Arc::clone(&clock);
    lab.node
        .set_clock(Arc::new(move || read.load(Ordering::SeqCst)));
    lab.library(&[("one.pcap", &support::capture(false))]);
    lab.node
        .set_leader(Some(Instant::now() + Duration::from_secs(600)));
    (lab, clock)
}

fn due(lab: &Lab) -> usize {
    scan_due(&lab.node).expect("a look").len()
}

#[test]
fn a_library_is_scanned_again_a_day_after_its_last_scan() {
    let (lab, clock) = lab("schedule-day");
    lab.scan();
    lab.media.file("two.pcap", &support::capture(true));
    clock.fetch_add(DAY - 1, Ordering::SeqCst);
    assert_eq!(due(&lab), 0, "a second early");
    clock.fetch_add(1, Ordering::SeqCst);
    assert_eq!(due(&lab), 1);
    assert_eq!(lab.ids("kind:capture").len(), 2, "the new file came in");
    assert_eq!(due(&lab), 0, "counted from this scan now");
}

#[test]
fn a_library_never_scanned_is_counted_from_the_first_look() {
    let (lab, clock) = lab("schedule-first");
    assert_eq!(due(&lab), 0, "a server that starts scans nothing");
    clock.fetch_add(DAY, Ordering::SeqCst);
    assert_eq!(due(&lab), 1);
}

#[test]
fn only_the_node_that_leads_scans() {
    let (lab, clock) = lab("schedule-leads");
    lab.scan();
    clock.fetch_add(DAY, Ordering::SeqCst);
    lab.node.set_leader(None);
    assert_eq!(due(&lab), 0);
}

#[test]
fn how_often_is_the_librarys_own_and_never_is_an_answer() {
    let (lab, clock) = lab("schedule-own");
    lab.scan();
    let (path, mut library) = {
        let all = lab.get("/api/v1/libraries").json();
        let one = all["libraries"][0].clone();
        let id = one["id"].as_str().expect("an id").to_owned();
        (format!("/api/v1/libraries/{id}"), one)
    };
    assert_eq!(library["settings"]["scan_every_s"], DAY);
    let mut every = |seconds: i64| {
        library["settings"]["scan_every_s"] = seconds.into();
        lab.put(&path, &library).status
    };
    assert_eq!(every(299), 400);
    assert_eq!(every(0), 204);
    clock.fetch_add(100 * DAY, Ordering::SeqCst);
    assert_eq!(due(&lab), 0, "turned off");
    assert_eq!(every(300), 204);
    assert_eq!(due(&lab), 1);
}

#[test]
fn a_removed_library_leaves_no_time_behind() {
    let (lab, _) = lab("schedule-removed");
    lab.scan();
    let kept = || {
        use areyto_core::Store as _;
        lab.node.store().settings(family::SCANNED).expect("read")
    };
    let id = kept().first().expect("its time").0.clone();
    assert_eq!(
        lab.delete_as(&format!("/api/v1/libraries/{id}"), Some(&lab.admin))
            .status,
        204
    );
    assert!(kept().is_empty());
}
