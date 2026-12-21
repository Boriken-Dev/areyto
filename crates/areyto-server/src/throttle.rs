//! How often a sign-in may be tried, asked before any account or directory is: a wrong password asked of a directory
//! counts toward locking that account there, so a try past the limit never reaches it.
//!
//! A try counts as a failure from the moment it is let through until it is said to have succeeded, so tries made at
//! once cannot pass together. Counts are this process's own: processes sharing a catalog each keep theirs.

use core::net::{IpAddr, Ipv6Addr};
use core::time::Duration;
use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use areyto_api::guatiao::{FromValue, Schema, ToValue};

/// The most failures remembered; past it the oldest is forgotten first.
pub const TRACKED: usize = 10_000;

/// `[access.throttle]`: each setting absent takes the default named.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields, default)]
pub struct Limits {
    /// How long a failure counts, in seconds: 900.
    pub window_s: Option<u64>,
    /// The failures one address may make at one account before it is refused: 3. Keep it below a directory's own
    /// lockout threshold.
    pub per_account: Option<usize>,
    /// The failures one address may make in all, and the certificates it may fail with: 10.
    pub per_address: Option<usize>,
    /// The failures at one account, from anywhere, after which each further try waits: 4.
    pub slow_after: Option<usize>,
    /// How much longer each such try waits, in seconds: 2.
    pub slow_s: Option<u64>,
    /// The longest it waits, in seconds: 30.
    pub slow_most_s: Option<u64>,
    /// The least time a refused try takes to be answered, in seconds: 2.
    pub refusal_s: Option<u64>,
}

impl Limits {
    fn window(&self) -> Duration {
        Duration::from_secs(self.window_s.unwrap_or(15 * 60))
    }

    /// The least time a refused try takes to be answered.
    pub fn refusal(&self) -> Duration {
        Duration::from_secs(self.refusal_s.unwrap_or(2))
    }

    /// How long a try waits after `failures` at its account.
    fn wait(&self, failures: usize) -> Duration {
        let past = (failures + 1).saturating_sub(self.slow_after.unwrap_or(4));
        let seconds = u64::try_from(past)
            .unwrap_or(u64::MAX)
            .saturating_mul(self.slow_s.unwrap_or(2));
        Duration::from_secs(seconds.min(self.slow_most_s.unwrap_or(30)))
    }
}

/// Where a try came from: an IPv6 client holds a whole /64. Clients whose address is not known are one source.
type Source = Option<IpAddr>;

#[derive(Debug)]
struct Failure {
    id: u64,
    at: Instant,
    source: Source,
    /// The account named, for a password; `None` for a certificate.
    account: Option<String>,
}

#[derive(Debug, Default)]
struct Failures {
    next: u64,
    kept: Vec<Failure>,
}

/// The failures in the window, and the limits they are held to.
#[derive(Debug, Default)]
pub struct Throttle {
    limits: Limits,
    failures: Mutex<Failures>,
}

/// A try that was let through; it counts as a failure until [`Throttle::succeeded`] takes it back.
#[derive(Debug)]
#[must_use]
pub struct Try {
    id: u64,
    /// How long to wait before asking about it.
    pub wait: Duration,
}

fn source(address: Option<IpAddr>) -> Source {
    match address?.to_canonical() {
        IpAddr::V6(ip) => {
            let network = ip.to_bits() & !u128::from(u64::MAX);
            Some(IpAddr::V6(Ipv6Addr::from_bits(network)))
        }
        ip => Some(ip),
    }
}

impl Throttle {
    /// A throttle under `limits`, with nothing counted.
    pub fn new(limits: Limits) -> Throttle {
        Throttle {
            limits,
            failures: Mutex::default(),
        }
    }

    /// The limits.
    pub fn limits(&self) -> &Limits {
        &self.limits
    }

    /// A try from `address` at `account` with a password, or with a certificate when `None`; `None` when there have
    /// been too many. Passwords and certificates are counted apart, so neither closes the other.
    pub fn begin(&self, address: Option<IpAddr>, account: Option<&str>) -> Option<Try> {
        self.begin_at(Instant::now(), address, account)
    }

    fn begin_at(
        &self,
        now: Instant,
        address: Option<IpAddr>,
        account: Option<&str>,
    ) -> Option<Try> {
        let source = source(address);
        // As a directory compares names, so a change of case is no new account.
        let account = account.map(|name| name.trim().to_lowercase());
        let mut failures = self.failures.lock().unwrap_or_else(PoisonError::into_inner);
        let window = self.limits.window();
        failures
            .kept
            .retain(|f| now.saturating_duration_since(f.at) < window);
        let count = |matches: &dyn Fn(&Failure) -> bool| {
            failures.kept.iter().filter(|f| matches(f)).count()
        };
        let from_here = count(&|f| f.source == source && f.account.is_some() == account.is_some());
        if from_here >= self.limits.per_address.unwrap_or(10) {
            return None;
        }
        let mut wait = Duration::ZERO;
        if account.is_some() {
            if count(&|f| f.source == source && f.account == account)
                >= self.limits.per_account.unwrap_or(3)
            {
                return None;
            }
            wait = self.limits.wait(count(&|f| f.account == account));
        }
        if failures.kept.len() >= TRACKED {
            failures.kept.remove(0);
        }
        failures.next += 1;
        let id = failures.next;
        failures.kept.push(Failure {
            id,
            at: now,
            source,
            account,
        });
        Some(Try { id, wait })
    }

    /// Takes back a try that was no failure.
    pub fn succeeded(&self, tried: &Try) {
        self.failures
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .kept
            .retain(|f| f.id != tried.id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn from(text: &str) -> Option<IpAddr> {
        Some(text.parse().expect("an address"))
    }

    fn tries(throttle: &Throttle, address: &str, account: Option<&str>) -> usize {
        (0..100)
            .take_while(|_| throttle.begin(from(address), account).is_some())
            .count()
    }

    #[test]
    fn an_address_has_three_failures_at_an_account_and_ten_in_all() {
        let throttle = Throttle::default();
        assert_eq!(tries(&throttle, "10.0.0.9", Some("ana")), 3);
        assert_eq!(
            tries(&throttle, "10.0.0.9", Some(" ANA ")),
            0,
            "one account however it is written"
        );
        assert_eq!(tries(&throttle, "::ffff:10.0.0.9", Some("ana")), 0);
        for name in ["b", "c"] {
            assert_eq!(tries(&throttle, "10.0.0.9", Some(name)), 3, "{name}");
        }
        assert_eq!(tries(&throttle, "10.0.0.9", Some("d")), 1, "the tenth");
        assert_eq!(tries(&throttle, "10.0.0.8", Some("ana")), 3);
        assert_eq!(tries(&throttle, "10.0.0.9", None), 10, "certificates apart");
    }

    #[test]
    fn an_ipv6_network_is_one_source_and_so_are_the_unknown() {
        let throttle = Throttle::default();
        assert_eq!(tries(&throttle, "2001:db8::1", Some("ana")), 3);
        assert_eq!(tries(&throttle, "2001:db8::ffff:2", Some("ana")), 0);
        assert_eq!(tries(&throttle, "2001:db8:0:1::1", Some("ana")), 3);
        for _ in 0..3 {
            assert!(throttle.begin(None, Some("ana")).is_some());
        }
        assert!(throttle.begin(None, Some("ana")).is_none());
    }

    #[test]
    fn a_success_is_taken_back_and_a_failure_is_forgotten_after_the_window() {
        let throttle = Throttle::default();
        let start = Instant::now();
        for _ in 0..50 {
            let tried = throttle
                .begin_at(start, from("10.0.0.9"), Some("ana"))
                .expect("let through");
            throttle.succeeded(&tried);
        }
        let fails = |at: Duration| {
            throttle
                .begin_at(start + at, from("10.0.0.9"), Some("ana"))
                .is_some()
        };
        for _ in 0..3 {
            assert!(fails(Duration::ZERO));
        }
        assert!(!fails(Duration::from_secs(899)));
        assert!(fails(Duration::from_secs(900)));
    }

    #[test]
    fn tries_at_one_account_from_many_addresses_wait_longer_and_longer() {
        let throttle = Throttle::default();
        let waits: Vec<u64> = (0..24)
            .map(|n| {
                throttle
                    .begin(from(&format!("10.0.0.{n}")), Some("ana"))
                    .expect("let through")
                    .wait
                    .as_secs()
            })
            .collect();
        assert_eq!(waits[..7], [0, 0, 0, 0, 2, 4, 6]);
        assert_eq!(waits[23], 30);
        let other = throttle.begin(from("10.0.0.1"), Some("ben"));
        assert_eq!(other.expect("let through").wait, Duration::ZERO);
    }

    #[test]
    fn tries_made_at_once_do_not_pass_together() {
        let throttle = Throttle::default();
        let passed: usize = std::thread::scope(|scope| {
            let threads: Vec<_> = (0..20)
                .map(|_| {
                    scope.spawn(|| {
                        usize::from(throttle.begin(from("10.0.0.9"), Some("ana")).is_some())
                    })
                })
                .collect();
            threads
                .into_iter()
                .map(|t| t.join().expect("a thread"))
                .sum()
        });
        assert_eq!(passed, 3);
    }
}
