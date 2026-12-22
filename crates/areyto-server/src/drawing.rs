//! Turns at making pictures. One decoded photograph takes hundreds of megabytes, and a page of a grid asks for sixty at
//! once, so only a few are made at a time and the rest wait.

use std::sync::{Condvar, Mutex, PoisonError};

/// The most pictures made at once, however many processors there are.
pub const MOST: usize = 4;

/// Who is making a picture now.
#[derive(Debug)]
pub struct Drawing {
    free: Mutex<usize>,
    freed: Condvar,
}

impl Drawing {
    /// `turns` at once, at least one.
    pub fn new(turns: usize) -> Drawing {
        Drawing {
            free: Mutex::new(turns.max(1)),
            freed: Condvar::new(),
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
        let mut free = self
            .freed
            .wait_while(free, |free| *free == 0)
            .unwrap_or_else(PoisonError::into_inner);
        *free -= 1;
        Turn(self)
    }
}

/// A turn at making a picture.
#[derive(Debug)]
#[must_use]
pub struct Turn<'a>(&'a Drawing);

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        *self.0.free.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        self.0.freed.notify_one();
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
