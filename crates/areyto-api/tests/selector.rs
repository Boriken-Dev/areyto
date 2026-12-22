//! The core's selector kinds: `time`, `units` and `region` read, refuse what is not one, and are written back plainly.

use areyto_api::facets::Selector;
use areyto_api::guatiao::Status;
use areyto_api::names;
use areyto_api::selector::{self, Region, TimeRange};

fn of(kind: &str, value: &str) -> Selector {
    Selector {
        kind: kind.to_string(),
        value: value.to_string(),
    }
}

#[test]
fn a_time_reads_with_or_without_an_end() {
    assert_eq!(
        selector::time("1000-2500").ok(),
        Some(TimeRange {
            start_ms: 1000,
            end_ms: Some(2500)
        })
    );
    assert_eq!(
        selector::time(" 30000 - ").ok(),
        Some(TimeRange {
            start_ms: 30000,
            end_ms: None
        })
    );
    for bad in ["", "1000", "a-2", "2000-1000", "1000-1000", "-5-10"] {
        let refused = selector::time(bad).expect_err(bad);
        assert_eq!(refused.status, Status::GUATIAO_ERR_BAD_VALUE, "{bad}");
        assert!(refused.to_string().contains(bad), "{refused}");
    }
}

#[test]
fn units_read_first_to_last_both_included() {
    assert_eq!(selector::units("0-0").ok(), Some((0, 0)));
    assert_eq!(selector::units("3-17").ok(), Some((3, 17)));
    for bad in ["3", "17-3", "x-1", "-1-2"] {
        assert!(selector::units(bad).is_err(), "{bad}");
    }
}

#[test]
fn a_region_is_a_rectangle_inside_the_picture() {
    assert_eq!(
        selector::region("0.25,0,0.5,1").ok(),
        Some(Region {
            x: 0.25,
            y: 0.0,
            w: 0.5,
            h: 1.0
        })
    );
    assert!(
        selector::region("0.5,0.75,0.5,0.25").is_ok(),
        "touching the right and bottom edges"
    );
    for bad in [
        "0,0,0,1",
        "0,0,1",
        "0.6,0,0.5,1",
        "0,0.5,1,0.6",
        "-0.1,0,0.5,0.5",
        "a,0,1,1",
    ] {
        assert!(selector::region(bad).is_err(), "{bad}");
    }
}

#[test]
fn the_core_s_kinds_are_written_back_plainly() {
    assert_eq!(
        selector::normalise(&of(names::selector::TIME, "0010-020")).ok(),
        Some(of(names::selector::TIME, "10-20"))
    );
    assert_eq!(
        selector::normalise(&of(names::selector::TIME, "5-")).ok(),
        Some(of(names::selector::TIME, "5-"))
    );
    assert_eq!(
        selector::normalise(&of(names::selector::UNITS, " 2 - 4")).ok(),
        Some(of(names::selector::UNITS, "2-4"))
    );
    assert_eq!(
        selector::normalise(&of(names::selector::REGION, "0.50,0.5,0.25,0.25")).ok(),
        Some(of(names::selector::REGION, "0.5,0.5,0.25,0.25"))
    );
    let theirs =
        selector::normalise(&of(names::selector::FILTER, "udp")).expect_err("a type's kind");
    assert_eq!(theirs.status, Status::GUATIAO_ERR_UNSUPPORTED);
}

#[test]
fn a_selector_starts_where_its_slice_does() {
    assert_eq!(Selector::time(1500, None).start(), Some(1500));
    assert_eq!(Selector::units(4, 9).start(), Some(4));
    assert_eq!(
        of(names::selector::FLOW, "tcp 10.0.0.1:1 10.0.0.2:2").start(),
        None
    );
    assert_eq!(of(names::selector::TIME, "nonsense").start(), None);
}

#[test]
fn a_run_of_slices_is_spanned_by_one() {
    let span = |slices: &[Selector]| selector::union(slices).map(|s| s.value);
    assert_eq!(
        span(&[
            of("time", "5000-9000"),
            of("time", "1000-2000"),
            of("time", "2000-3000")
        ])
        .ok()
        .as_deref(),
        Some("1000-9000")
    );
    assert_eq!(
        span(&[of("time", "1000-2000"), of("time", "2000-")])
            .ok()
            .as_deref(),
        Some("1000-"),
        "an open end stays open"
    );
    assert_eq!(
        span(&[of("units", "7-11"), of("units", "0-6")])
            .ok()
            .as_deref(),
        Some("0-11")
    );
    for refused in [
        vec![],
        vec![of("time", "1-2"), of("units", "0-1")],
        vec![of("region", "0,0,1,1")],
        vec![of("time", "nope")],
    ] {
        assert!(selector::union(&refused).is_err(), "{refused:?}");
    }
}
