//! Leases: of two holders exactly one holds `leader`; when it stops renewing, the other takes it
//! within one lease period.

mod common;

use core::time::Duration;

use areyto_core::lease;

#[test]
fn exactly_one_of_two_holders_holds_the_lease() {
    let db = common::TempDb::new("leases-one");
    let ttl = Duration::from_secs(60);
    let held: Vec<bool> = std::thread::scope(|scope| {
        let tries: Vec<_> = ["one", "two"]
            .into_iter()
            .map(|holder| {
                let db = &db;
                scope.spawn(move || {
                    let mut store = db.open();
                    lease::acquire(&mut store, lease::LEADER, holder, ttl).expect("a try")
                })
            })
            .collect();
        tries
            .into_iter()
            .map(|t| t.join().expect("a holder"))
            .collect()
    });
    assert_eq!(held.iter().filter(|h| **h).count(), 1, "{held:?}");
    let mut store = db.open();
    let holder = lease::holder(&store, lease::LEADER).expect("a read");
    let winner = if held[0] { "one" } else { "two" };
    assert_eq!(holder.as_deref(), Some(winner));
    assert!(lease::renew(&mut store, lease::LEADER, winner, ttl).expect("a renewal"));
    let loser = if held[0] { "two" } else { "one" };
    assert!(!lease::renew(&mut store, lease::LEADER, loser, ttl).expect("a renewal"));
    assert!(!lease::acquire(&mut store, lease::LEADER, loser, ttl).expect("a try"));
}

#[test]
fn the_other_takes_it_within_one_period_once_renewal_stops() {
    let mut store = common::store();
    let ttl = Duration::from_millis(300);
    assert!(lease::acquire(&mut store, lease::LEADER, "first", ttl).expect("a try"));
    let stopped = std::time::Instant::now();
    let mut taken = false;
    while stopped.elapsed() < ttl * 2 {
        if lease::acquire(&mut store, lease::LEADER, "second", ttl).expect("a try") {
            taken = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    assert!(taken, "the lease never moved");
    assert!(
        stopped.elapsed() <= ttl + Duration::from_millis(150),
        "{:?}",
        stopped.elapsed()
    );
    assert!(!lease::renew(&mut store, lease::LEADER, "first", ttl).expect("a renewal"));
    lease::release(&mut store, lease::LEADER, "second").expect("a release");
    assert_eq!(lease::holder(&store, lease::LEADER).expect("a read"), None);
    assert!(lease::acquire(&mut store, lease::LEADER, "first", ttl).expect("a try"));
}
