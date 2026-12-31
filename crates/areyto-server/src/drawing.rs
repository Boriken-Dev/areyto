//! Turns at making pictures. One decoded photograph takes hundreds of megabytes, and a page of a grid asks for sixty at
//! once, so only a few are made at a time and the rest wait. A job's picture waits behind everyone else's.

use core::sync::atomic::{AtomicUsize, Ordering};
use core::time::Duration;
use std::sync::{Condvar, Mutex, PoisonError};

/// The most pictures made at once, however many processors there are.
pub const MOST: usize = 4;

/// Who is making a picture now.
#[derive(Debug)]
pub struct Drawing {
    free: Mutex<usize>,
    freed: Condvar,
    /// The requests of people waiting, changed under `free`'s lock.
    watched: AtomicUsize,
}

impl Drawing {
    /// `turns` at once, at least one.
    pub fn new(turns: usize) -> Drawing {
        Drawing {
            free: Mutex::new(turns.max(1)),
            freed: Condvar::new(),
            watched: AtomicUsize::new(0),
        }
    }

    /// Half the machine's processors, from 1 to [`MOST`].
    pub fn of_this_machine() -> Drawing {
        let processors = std::thread::available_parallelism().map_or(1, usize::from);
        Drawing::new((processors / 2).min(MOST))
    }

    /// Waits for a turn, which lasts until it is dropped. It blocks: never call it on an async worker.
    pub fn turn(&self) -> Turn<'_> {
        let free = self.free.lock().unwrap_or_else(PoisonError::into_inner);
        self.watched.fetch_add(1, Ordering::Relaxed);
        let mut free = self
            .freed
            .wait_while(free, |free| *free == 0)
            .unwrap_or_else(PoisonError::into_inner);
        self.watched.fetch_sub(1, Ordering::Relaxed);
        *free -= 1;
        // A job waiting behind may have one of the turns left.
        self.freed.notify_all();
        Turn(self)
    }

    /// A turn for a job, taken only when nobody's request waits for one; `None` when none came within `wait`.
    pub(crate) fn turn_behind(&self, wait: Duration) -> Option<Turn<'_>> {
        let free = self.free.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut free, timed) = self
            .freed
            .wait_timeout_while(free, wait, |free| {
                *free == 0 || self.watched.load(Ordering::Relaxed) > 0
            })
            .unwrap_or_else(PoisonError::into_inner);
        if timed.timed_out() {
            return None;
        }
        *free -= 1;
        Some(Turn(self))
    }
}

/// A turn at making a picture.
#[derive(Debug)]
#[must_use]
pub struct Turn<'a>(&'a Drawing);

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        *self.0.free.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        // All, since a job woken alone would leave the turn to nobody.
        self.0.freed.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use core::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[test]
    fn no_more_than_the_turns_there_are_run_at_once_and_all_get_one() {
        let drawing = Drawing::new(2);
        let (now, most, done) = (
            AtomicUsize::new(0),
            AtomicUsize::new(0),
            AtomicUsize::new(0),
        );
        std::thread::scope(|threads| {
            for _ in 0..12 {
                threads.spawn(|| {
                    let turn = drawing.turn();
                    most.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                    std::thread::yield_now();
                    now.fetch_sub(1, Ordering::SeqCst);
                    done.fetch_add(1, Ordering::SeqCst);
                    drop(turn);
                });
            }
        });
        assert!(most.load(Ordering::SeqCst) <= 2);
        assert_eq!(done.load(Ordering::SeqCst), 12);
    }

    #[test]
    fn a_jobs_turn_comes_after_a_persons() {
        let drawing = Drawing::new(1);
        let held = drawing.turn();
        assert!(drawing.turn_behind(Duration::ZERO).is_none());
        let order = Mutex::new(Vec::new());
        let took = |who| order.lock().expect("the order").push(who);
        std::thread::scope(|threads| {
            threads.spawn(|| {
                let turn = drawing.turn_behind(Duration::from_secs(60));
                took("job");
                drop(turn.expect("a turn"));
            });
            threads.spawn(|| {
                let _turn = drawing.turn();
                took("person");
            });
            while drawing.watched.load(Ordering::Relaxed) == 0 {
                std::thread::yield_now();
            }
            drop(held);
        });
        assert_eq!(*order.lock().expect("the order"), ["person", "job"]);
    }

    #[test]
    fn a_turn_whose_work_panics_is_given_back() {
        let drawing = Drawing::new(1);
        let failed = std::thread::scope(|threads| {
            threads
                .spawn(|| {
                    let _turn = drawing.turn();
                    panic!("a picture that fails");
                })
                .join()
        });
        assert!(failed.is_err());
        let _turn = drawing.turn();
    }
}
