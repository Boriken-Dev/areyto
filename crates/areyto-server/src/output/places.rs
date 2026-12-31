//! The engine runs at work for outputs given by unit. A unit reads a stretch of its item through an engine, so only so
//! many run at once; a unit kept from before runs none and waits for nobody. The count is its own: it takes no making's
//! place, and no making takes one of these.

use alloc::sync::Arc;
use core::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use core::time::Duration;
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Instant;

use areyto_api::error;
use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::guatiao::{Map, Value};
use cibucan::model::{Ask, Limit, Progress};
use cibucan::{Run, moved};

extern crate alloc;

/// How long a run waits for a place before the request is told to come again.
const WAIT: Duration = Duration::from_secs(20);
/// The seconds after which the request is told to come again.
const AGAIN_S: u64 = 2;

/// How many such runs there may be at once, and how many more there is room for.
#[derive(Debug)]
pub(crate) struct Places {
    free: Mutex<usize>,
    changed: Condvar,
    wait: Duration,
    /// The requests of people waiting, changed under `free`'s lock: a job takes no place while there is one.
    watched: AtomicUsize,
}

impl Places {
    pub(crate) fn new(most: usize) -> Places {
        Places {
            free: Mutex::new(most.max(1)),
            changed: Condvar::new(),
            wait: WAIT,
            watched: AtomicUsize::new(0),
        }
    }
}

/// One request that may want a place, and whether whoever made it is still there.
#[derive(Debug)]
pub(crate) struct Asker {
    places: Arc<Places>,
    gone: AtomicBool,
    /// A job's, which waits behind people's requests.
    behind: bool,
}

impl Asker {
    pub(crate) fn new(places: Arc<Places>) -> Asker {
        Asker {
            places,
            gone: AtomicBool::new(false),
            behind: false,
        }
    }

    /// A job's: it takes a place only when nobody's request waits for one.
    pub(crate) fn behind(places: Arc<Places>) -> Asker {
        Asker {
            behind: true,
            ..Asker::new(places)
        }
    }

    /// Ends this request's wait, now and later.
    pub(crate) fn leave(&self) {
        // Under the lock, so a wait that has looked is already listening.
        let free = self
            .places
            .free
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        self.gone.store(true, Ordering::Release);
        drop(free);
        self.places.changed.notify_all();
    }

    /// A place, waited for while there is none. It blocks: never call it on an async worker.
    ///
    /// # Errors
    ///
    /// Busy, saying when to come again, when none came free in time; gone when the request's maker left.
    pub(crate) fn place(&self) -> Result<Place, ProviderError> {
        let until = Instant::now() + self.places.wait;
        let mut free = self
            .places
            .free
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let watched = &self.places.watched;
        if !self.behind {
            watched.fetch_add(1, Ordering::Relaxed);
        }
        let got = loop {
            if self.gone.load(Ordering::Acquire) {
                break Err(error::gone("whoever asked has gone"));
            }
            if *free > 0 && !(self.behind && watched.load(Ordering::Relaxed) > 0) {
                *free -= 1;
                break Ok(Place(Arc::clone(&self.places)));
            }
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break Err(error::busy_for(
                    AGAIN_S,
                    "the node is reading as many stretches as it may",
                ));
            }
            free = self
                .places
                .changed
                .wait_timeout(free, left)
                .unwrap_or_else(PoisonError::into_inner)
                .0;
        };
        if !self.behind {
            watched.fetch_sub(1, Ordering::Relaxed);
            // A job waiting behind may have a place now.
            self.places.changed.notify_all();
        }
        got
    }
}

/// Ends its asker's wait if the request is dropped before it is answered.
#[derive(Debug)]
pub(crate) struct Waiting(Option<Arc<Asker>>);

impl Waiting {
    pub(crate) fn new(asker: Arc<Asker>) -> Waiting {
        Waiting(Some(asker))
    }

    /// The request was answered: what it was given may still run engines as it is read.
    pub(crate) fn answered(mut self) {
        self.0 = None;
    }
}

impl Drop for Waiting {
    fn drop(&mut self) {
        if let Some(asker) = &self.0 {
            asker.leave();
        }
    }
}

/// A place at an engine, held until it is dropped.
#[derive(Debug)]
#[must_use]
pub(crate) struct Place(Arc<Places>);

impl Drop for Place {
    fn drop(&mut self) {
        *self.0.free.lock().unwrap_or_else(PoisonError::into_inner) += 1;
        // All, since a waiter that has left takes none.
        self.0.changed.notify_all();
    }
}

/// A run that holds a place until it ends, fails, is cancelled or is dropped.
pub(crate) struct Placed {
    run: Object<dyn Run>,
    place: Option<Place>,
}

impl Placed {
    pub(crate) fn new(run: Object<dyn Run>, place: Place) -> Placed {
        Placed {
            run,
            place: Some(place),
        }
    }

    fn after<T>(&mut self, answer: Result<T, ProviderError>) -> Result<T, ProviderError> {
        if answer.is_err() {
            self.place = None;
        }
        answer
    }
}

impl Run for Placed {
    fn poll(&mut self) -> Result<u32, ProviderError> {
        let answer = self.run.poll();
        self.after(answer)
    }

    fn offer(&mut self, input: u32, units: &mut [u8]) -> Result<u64, ProviderError> {
        let answer = self.run.offer(input, units);
        self.after(answer)
    }

    fn pull(&mut self, output: u32, units: &mut [u8]) -> Result<u64, ProviderError> {
        let answer = self.run.pull(output, units);
        // A run of one output is over with it.
        if answer.as_ref().is_ok_and(|said| said & moved::ENDED != 0)
            && self.run.outputs().is_ok_and(|outputs| outputs <= 1)
        {
            self.place = None;
        }
        self.after(answer)
    }

    fn end(&mut self, input: u32) -> Result<(), ProviderError> {
        let answer = self.run.end(input);
        self.after(answer)
    }

    fn outputs(&mut self) -> Result<u32, ProviderError> {
        self.run.outputs()
    }

    fn describe(&mut self, output: u32) -> Result<Map, ProviderError> {
        self.run.describe(output)
    }

    fn progress(&mut self) -> Result<Progress, ProviderError> {
        self.run.progress()
    }

    fn cancel(&mut self) -> Result<(), ProviderError> {
        let answer = self.run.cancel();
        self.place = None;
        answer
    }

    fn described(&mut self, input: u32, description: &Map) -> Result<(), ProviderError> {
        self.run.described(input, description)
    }

    fn hold(&mut self, output: u32, limit: Limit) -> Result<(), ProviderError> {
        self.run.hold(output, limit)
    }

    fn ask(&mut self, output: u32, name: &str, value: &Value) -> Result<(), ProviderError> {
        self.run.ask(output, name, value)
    }

    fn asking(&mut self) -> Result<Vec<Ask>, ProviderError> {
        self.run.asking()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn places(most: usize, wait: Duration) -> Arc<Places> {
        Arc::new(Places {
            wait,
            ..Places::new(most)
        })
    }

    /// A run that does nothing but end, or fail, when it is pulled.
    struct Ends(bool);

    impl Run for Ends {
        fn poll(&mut self) -> Result<u32, ProviderError> {
            Ok(0)
        }
        fn offer(&mut self, _: u32, _: &mut [u8]) -> Result<u64, ProviderError> {
            Ok(0)
        }
        fn pull(&mut self, _: u32, _: &mut [u8]) -> Result<u64, ProviderError> {
            match self.0 {
                true => Ok(moved::ENDED),
                false => Err(error::internal("it failed")),
            }
        }
        fn end(&mut self, _: u32) -> Result<(), ProviderError> {
            Ok(())
        }
        fn outputs(&mut self) -> Result<u32, ProviderError> {
            Ok(1)
        }
        fn describe(&mut self, _: u32) -> Result<Map, ProviderError> {
            Ok(Map::new())
        }
        fn progress(&mut self) -> Result<Progress, ProviderError> {
            Ok(Progress::default())
        }
        fn cancel(&mut self) -> Result<(), ProviderError> {
            Ok(())
        }
    }

    fn free(places: &Places) -> usize {
        *places.free.lock().expect("the count")
    }

    #[test]
    fn a_run_holds_its_place_until_it_ends_fails_is_cancelled_or_is_dropped() {
        let places = places(1, Duration::ZERO);
        let asker = Asker::new(Arc::clone(&places));
        let run = |ends| Placed::new(Ends(ends).into_object(), asker.place().expect("a place"));

        let mut ending = run(true);
        assert_eq!(free(&places), 0);
        let why = asker.place().expect_err("none is free");
        assert_eq!(error::retry_after(&why), Some(AGAIN_S), "{why}");
        ending.pull(0, &mut []).expect("ended");
        assert_eq!(free(&places), 1, "given back at its end");

        let mut failing = run(false);
        // The one that ended is dropped after it gave its place back: it gives none back twice.
        drop(ending);
        assert_eq!(free(&places), 0);
        failing.pull(0, &mut []).expect_err("failed");
        assert_eq!(free(&places), 1, "given back at its failure");

        let mut cancelled = run(true);
        cancelled.cancel().expect("cancelled");
        assert_eq!(free(&places), 1, "given back when cancelled");

        drop(run(true));
        assert_eq!(free(&places), 1, "given back when dropped");
    }

    #[test]
    fn a_place_held_by_work_that_panics_is_given_back() {
        let places = places(1, Duration::ZERO);
        let failed = std::thread::scope(|threads| {
            threads
                .spawn(|| {
                    let _place = Asker::new(Arc::clone(&places)).place().expect("a place");
                    panic!("a run that fails");
                })
                .join()
        });
        assert!(failed.is_err());
        assert_eq!(free(&places), 1);
    }

    #[test]
    fn a_request_dropped_unanswered_leaves_and_an_answered_one_stays() {
        let places = places(1, Duration::ZERO);
        let dropped = Arc::new(Asker::new(Arc::clone(&places)));
        drop(Waiting::new(Arc::clone(&dropped)));
        let why = dropped.place().expect_err("it left");
        assert!(!error::is_busy(&why), "{why}");
        let answered = Arc::new(Asker::new(Arc::clone(&places)));
        Waiting::new(Arc::clone(&answered)).answered();
        drop(answered.place().expect("still there"));
    }

    #[test]
    fn a_job_takes_a_place_after_the_person_who_waits_for_one() {
        let places = places(1, Duration::from_secs(60));
        let held = Asker::new(Arc::clone(&places)).place().expect("a place");
        let person = Asker::new(Arc::clone(&places));
        let job = Asker::behind(Arc::clone(&places));
        let order = Mutex::new(Vec::new());
        let take = |asker: &Asker, who| {
            let place = asker.place().expect("a place");
            order.lock().expect("the order").push(who);
            drop(place);
        };
        std::thread::scope(|threads| {
            threads.spawn(|| take(&job, "job"));
            threads.spawn(|| take(&person, "person"));
            while places.watched.load(Ordering::Relaxed) == 0 {
                std::thread::yield_now();
            }
            drop(held);
        });
        assert_eq!(*order.lock().expect("the order"), ["person", "job"]);
    }

    #[test]
    fn a_wait_ends_with_a_place_or_with_the_asker_gone() {
        let places = places(1, Duration::from_secs(60));
        let held = Asker::new(Arc::clone(&places)).place().expect("a place");
        let leaving = Asker::new(Arc::clone(&places));
        let staying = Asker::new(Arc::clone(&places));
        std::thread::scope(|threads| {
            let left = threads.spawn(|| leaving.place().map(drop));
            let got = threads.spawn(|| staying.place().map(drop));
            leaving.leave();
            let why = left.join().expect("waited").expect_err("it left");
            assert!(!error::is_busy(&why), "{why}");
            drop(held);
            got.join().expect("waited").expect("the place given back");
        });
        assert_eq!(free(&places), 1);
    }
}
