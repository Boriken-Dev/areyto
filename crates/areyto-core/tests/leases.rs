//! Leases: of two holders exactly one holds `leader`; when it stops renewing, the other takes it
//! within one lease period.

mod common;

use core::time::Duration;

use areyto_core::nodes::LEADER;
use common::{acquire, leader, release};

/// Whether `holder` still held `leader`, which it then holds `ttl` longer.
fn renew(store: &areyto_core::DbStore, holder: &str, ttl: Duration) -> bool {
    store
        .leases(|leases, tx| leases.renew(tx, LEADER, holder, ttl))
        .expect("a renewal")
        .is_some()
}

#[test]
fn exactly_one_of_two_holders_holds_the_lease() {
    let db = common::TempDb::new("leases-one");
    let ttl = Duration::from_secs(60);
    let held: Vec<bool> = std::thread::scope(|scope| {
        let tries: Vec<_> = ["one", "two"]
            .into_iter()
            .map(|holder| {
                let db = &db;
                scope.spawn(move || acquire(&db.open(), holder, ttl))
            })
            .collect();
        tries
            .into_iter()
            .map(|t| t.join().expect("a holder"))
            .collect()
    });
    assert_eq!(held.iter().filter(|h| **h).count(), 1, "{held:?}");
    let store = db.open();
    let winner = if held[0] { "one" } else { "two" };
    assert_eq!(leader(&store).as_deref(), Some(winner));
    assert!(renew(&store, winner, ttl));
    let loser = if held[0] { "two" } else { "one" };
    assert!(!renew(&store, loser, ttl));
    assert!(!acquire(&store, loser, ttl));
}

#[test]
fn the_other_takes_it_within_one_period_once_renewal_stops() {
    let store = common::store();
    let ttl = Duration::from_millis(300);
    assert!(acquire(&store, "first", ttl));
    let stopped = std::time::Instant::now();
    let mut taken = false;
    while stopped.elapsed() < ttl * 2 {
        if acquire(&store, "second", ttl) {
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
    assert!(!renew(&store, "first", ttl));
    release(&store, "second");
    assert_eq!(leader(&store), None);
    assert!(acquire(&store, "first", ttl));
}
