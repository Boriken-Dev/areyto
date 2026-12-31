use super::*;
use areyto_api::kinds::output::{Engine, Offers, OutputAsk, OutputInfo};
use areyto_api::{ByteStream, error};
use cibucan::outlet::OutletInfo;
use cibucan::{Open, Run};
use core::sync::atomic::AtomicUsize;
use std::path::PathBuf;

static TEMP: AtomicUsize = AtomicUsize::new(0);

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        Self(std::env::temp_dir().join(format!(
            "areyto-makings-{}-{}",
            std::process::id(),
            TEMP.fetch_add(1, Ordering::Relaxed)
        )))
    }

    fn service(&self, limit: u32) -> Makings {
        let cache = Arc::new(Cache::open(&self.0, 64 * 1024 * 1024, "piece").expect("cache"));
        let mut makings = Makings::new(cache, Some(limit));
        makings.timeout = Duration::from_secs(1);
        makings
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

struct Empty;

impl Lent for Empty {
    fn open(&mut self, _: u64) -> Result<Object<dyn ByteStream>, ProviderError> {
        Err(error::unsupported("test"))
    }
    fn beside(&mut self, _: &str) -> Result<Object<dyn ByteStream>, ProviderError> {
        Err(error::unsupported("test"))
    }
    fn engines(&mut self) -> Result<Vec<Engine>, ProviderError> {
        Ok(Vec::new())
    }
    fn run(
        &mut self,
        _: &str,
        _: Open,
        _: Object<dyn Signal>,
    ) -> Result<Object<dyn Run>, ProviderError> {
        Err(error::unsupported("test"))
    }
    fn outlets(&mut self) -> Result<Vec<OutletInfo>, ProviderError> {
        Ok(Vec::new())
    }
    fn recall(&mut self, _: &str) -> Result<Option<areyto_api::guatiao::Bytes>, ProviderError> {
        Ok(None)
    }
    fn remember(&mut self, _: &str, _: &[u8]) -> Result<(), ProviderError> {
        Ok(())
    }
}

#[derive(Clone)]
enum Behavior {
    Normal,
    Started,
    /// The piece after the first takes a while, and the fourth waits for the test.
    Slow(Arc<Mutex<std::sync::mpsc::Receiver<()>>>),
    Wake,
    Panic,
    Silent,
    Blocked(Arc<Mutex<std::sync::mpsc::Receiver<()>>>),
    /// It takes a while to end.
    Lingering,
    Backward,
    Forward,
    Large,
    Oversized,
}

struct Provider {
    behavior: Behavior,
    begins: Mutex<Vec<u64>>,
    calls: AtomicUsize,
}

impl Provider {
    fn new(behavior: Behavior) -> Arc<Self> {
        Arc::new(Self {
            behavior,
            begins: Mutex::default(),
            calls: AtomicUsize::new(0),
        })
    }

    /// The job of one rendition of an offer named `key`, of 30 pieces a minute long.
    fn job(self: &Arc<Self>, key: &str) -> Job {
        self.rendition(key, "one", &[])
    }

    fn rendition(self: &Arc<Self>, key: &str, rendition: &str, beside: &[&str]) -> Job {
        Job {
            cache_key: format!("{key}-{rendition}"),
            group: key.to_string(),
            beside: beside.iter().map(ToString::to_string).collect(),
            provider: key.to_string(),
            output: Arc::clone(self) as Arc<dyn Output>,
            item: OutputItem::default(),
            key: key.to_string(),
            rendition: rendition.to_string(),
            lent: Arc::new(|| Empty.into_object()),
            pieces: (0..30)
                .map(|number| Piece {
                    number,
                    start_ms: number * 60_000,
                    length_ms: 60_000,
                    ..Piece::default()
                })
                .collect(),
            varies: false,
        }
    }
}

impl Output for Provider {
    fn describe(&self) -> Result<OutputInfo, ProviderError> {
        Ok(OutputInfo::default())
    }

    fn offers(
        &self,
        _: OutputItem,
        _: OutputAsk,
        _: Object<dyn Lent>,
    ) -> Result<Offers, ProviderError> {
        Ok(Offers::default())
    }

    fn make(
        &self,
        _: OutputItem,
        _: String,
        _: String,
        first: u64,
        _: Object<dyn Lent>,
        wake: Object<dyn Signal>,
    ) -> Result<Object<dyn Making>, ProviderError> {
        lock(&self.begins).push(first);
        self.calls.fetch_add(1, Ordering::Release);
        Ok(TestMaking {
            behavior: self.behavior.clone(),
            at: first,
            wake: Some(wake),
            started: false,
        }
        .into_object())
    }
}

struct TestMaking {
    behavior: Behavior,
    at: u64,
    wake: Option<Object<dyn Signal>>,
    started: bool,
}

impl Making for TestMaking {
    fn next(&mut self) -> Result<Next, ProviderError> {
        let at = self.at;
        if matches!(self.behavior, Behavior::Wake)
            && let Some(wake) = self.wake.take()
        {
            std::thread::spawn(move || wake.wake())
                .join()
                .expect("the signal was called");
            return Ok(Next::Wait);
        }
        if matches!(self.behavior, Behavior::Started) && !self.started {
            self.started = true;
            return Ok(Next::Start {
                bytes: vec![b's'].into(),
            });
        }
        if let Behavior::Slow(release) = &self.behavior {
            match at {
                1 => std::thread::sleep(Duration::from_millis(400)),
                3 => drop(lock(release).recv_timeout(Duration::from_secs(30))),
                _ => {}
            }
        }
        self.at += 1;
        Ok(match &self.behavior {
            Behavior::Panic => panic!("the test provider panicked"),
            Behavior::Silent => Next::Wait,
            Behavior::Blocked(release) => {
                let _ = lock(release).recv_timeout(Duration::from_secs(30));
                Next::Ended
            }
            Behavior::Backward => Next::Piece {
                number: at - 1,
                bytes: vec![0].into(),
            },
            Behavior::Forward => Next::Piece {
                number: at + 1,
                bytes: vec![0].into(),
            },
            Behavior::Large if at == 0 => Next::Piece {
                number: at,
                bytes: vec![7; 33 * 1024 * 1024].into(),
            },
            Behavior::Large => Next::Ended,
            Behavior::Oversized => Next::Piece {
                number: at,
                bytes: vec![0; MAX_BYTES + 1].into(),
            },
            _ if at < 30 => Next::Piece {
                number: at,
                bytes: vec![at as u8].into(),
            },
            _ => Next::Ended,
        })
    }

    fn cancel(&mut self) -> Result<(), ProviderError> {
        if matches!(self.behavior, Behavior::Lingering) {
            std::thread::sleep(Duration::from_millis(300));
        }
        Ok(())
    }
}

/// A player of its own account.
fn viewer(who: &str, item: &str) -> Viewer {
    player(who, who, item)
}

fn player(who: &str, owner: &str, item: &str) -> Viewer {
    Viewer {
        who: who.to_string(),
        owner: owner.to_string(),
        item: item.to_string(),
        behind: false,
    }
}

fn piece(makings: &Makings, job: Job, at: usize, viewer: &Viewer) -> Result<Vec<u8>, ApiError> {
    makings.get(job, PieceRequest::Piece(at), viewer, Instant::now())
}

fn running(makings: &Makings) -> usize {
    lock(&makings.running).active()
}

#[test]
fn default_capacity_allows_two_on_any_machine() {
    for processors in [1, 2, 4, 7] {
        assert_eq!(capacity(None, processors), 2);
    }
    assert_eq!(capacity(Some(1), 12), 1);
    assert_eq!(capacity(None, 16), 4);
    let folder = Folder::new();
    let cache = Arc::new(Cache::open(&folder.0, 0, "piece").expect("cache"));
    assert!(Makings::new(cache, None).limit >= 2);
}

#[test]
fn failure_is_bounded_and_another_making_can_answer() {
    for (behavior, reason) in [
        // A provider's panic stops at its own boundary and is told as a failure.
        (Behavior::Panic, "failed while making the next piece"),
        (Behavior::Backward, "piece 0 out of order"),
        (Behavior::Forward, "piece 2 out of order"),
        (Behavior::Oversized, "256 MiB bound"),
    ] {
        let folder = Folder::new();
        let makings = folder.service(1);
        let bad = Provider::new(behavior);
        let error =
            piece(&makings, bad.job("a"), 1, &viewer("one", "a")).expect_err("the making fails");
        assert_eq!(error.code(), "provider_failed", "{error}");
        assert!(error.to_string().contains(reason), "{error}");
        let good = Provider::new(Behavior::Normal);
        assert_eq!(
            piece(&makings, good.job("b"), 0, &viewer("two", "b")).unwrap(),
            [0]
        );
    }
}

#[test]
fn a_piece_over_the_old_bound_is_handed_on() {
    let folder = Folder::new();
    let mut makings = folder.service(1);
    makings.timeout = Duration::from_secs(30);
    let provider = Provider::new(Behavior::Large);
    let mut job = provider.job("large");
    job.pieces.truncate(1);
    let bytes = piece(&makings, job, 0, &viewer("one", "a")).expect("a large piece");
    assert_eq!(bytes.len(), 33 * 1024 * 1024);
    assert!(bytes.iter().all(|byte| *byte == 7));
}

#[test]
fn a_piece_removed_after_indexing_is_made_again() {
    let folder = Folder::new();
    let makings = folder.service(1);
    let provider = Provider::new(Behavior::Normal);
    let who = viewer("one", "a");
    assert_eq!(piece(&makings, provider.job("a"), 1, &who).unwrap(), [1]);
    std::fs::remove_file(folder.0.join("a-one-2.piece")).expect("the indexed piece");
    assert_eq!(piece(&makings, provider.job("a"), 1, &who).unwrap(), [1]);
    assert_eq!(*lock(&provider.begins), [1, 1]);
}

#[test]
fn a_moving_listing_reuses_a_piece_by_number_after_its_position_changes() {
    let folder = Folder::new();
    let makings = folder.service(1);
    let provider = Provider::new(Behavior::Normal);
    let who = viewer("one", "a");
    assert_eq!(piece(&makings, provider.job("a"), 4, &who).unwrap(), [4]);
    let mut moved = provider.job("a");
    moved.pieces = moved.pieces.split_off(4);
    assert_eq!(piece(&makings, moved, 0, &who).unwrap(), [4]);
    assert_eq!(*lock(&provider.begins), [4]);
}

#[test]
fn a_request_with_little_time_left_does_not_end_the_making_it_began() {
    let folder = Folder::new();
    let makings = folder.service(1);
    let silent = Provider::new(Behavior::Silent);
    // All but a tenth of its second went before there was a making to wait for.
    let started = Instant::now()
        .checked_sub(Duration::from_millis(900))
        .expect("an earlier moment");
    let result = makings.get(
        silent.job("silent"),
        PieceRequest::Piece(0),
        &viewer("one", "a"),
        started,
    );
    assert_eq!(result, Err(ApiError::Busy(1)));
    assert_eq!(running(&makings), 1);
}

#[test]
fn a_silent_provider_times_out_with_a_retry() {
    let folder = Folder::new();
    let makings = folder.service(1);
    let silent = Provider::new(Behavior::Silent);
    let result = piece(&makings, silent.job("silent"), 0, &viewer("one", "a"));
    assert_eq!(result, Err(ApiError::Busy(1)));
    assert_eq!(running(&makings), 0);
}

#[test]
fn a_failure_is_told_to_who_asks_again_and_nothing_begins_for_it() {
    let folder = Folder::new();
    let makings = folder.service(1);
    let bad = Provider::new(Behavior::Forward);
    let who = viewer("one", "a");
    let first = piece(&makings, bad.job("a"), 0, &who).unwrap_err();
    assert_eq!(piece(&makings, bad.job("a"), 0, &who).unwrap_err(), first);
    assert_eq!(bad.calls.load(Ordering::Acquire), 1);
}

#[test]
fn a_slow_making_is_waited_for_again_rather_than_failed() {
    let folder = Folder::new();
    let makings = folder.service(1);
    let (release, held) = std::sync::mpsc::channel();
    let slow = Provider::new(Behavior::Slow(Arc::new(Mutex::new(held))));
    let who = viewer("one", "a");
    assert_eq!(piece(&makings, slow.job("a"), 0, &who).unwrap(), [0]);
    // The second comes within the wait, the fourth does not.
    let later = piece(&makings, slow.job("a"), 3, &who).unwrap_err();
    assert_eq!(later, ApiError::Busy(5));
    release.send(()).expect("it waits");
    assert_eq!(piece(&makings, slow.job("a"), 3, &who).unwrap(), [3]);
    assert_eq!(slow.calls.load(Ordering::Acquire), 1);
}

#[test]
fn two_viewers_join_and_a_distant_jump_starts_at_the_requested_piece() {
    let folder = Folder::new();
    let makings = folder.service(2);
    let provider = Provider::new(Behavior::Normal);
    let one = viewer("one", "a");
    let two = viewer("two", "a");
    assert_eq!(piece(&makings, provider.job("a"), 0, &one).unwrap(), [0]);
    assert_eq!(piece(&makings, provider.job("a"), 1, &two).unwrap(), [1]);
    assert_eq!(*lock(&provider.begins), [0]);
    assert_eq!(piece(&makings, provider.job("a"), 12, &one).unwrap(), [12]);
    assert_eq!(*lock(&provider.begins), [0, 12]);
    // The other still watches what the first left.
    assert_eq!(running(&makings), 2);
    assert_eq!(piece(&makings, provider.job("a"), 2, &two).unwrap(), [2]);
    // A cached piece from the later making does not move the first one's target forward.
    assert_eq!(piece(&makings, provider.job("a"), 12, &two).unwrap(), [12]);
    assert_eq!(running(&makings), 1);
    assert_eq!(*lock(&provider.begins), [0, 12]);
}

#[test]
fn who_jumps_alone_leaves_no_making_behind() {
    let folder = Folder::new();
    let makings = folder.service(1);
    let provider = Provider::new(Behavior::Normal);
    let one = viewer("one", "a");
    assert_eq!(piece(&makings, provider.job("a"), 0, &one).unwrap(), [0]);
    assert_eq!(piece(&makings, provider.job("a"), 12, &one).unwrap(), [12]);
    assert_eq!(running(&makings), 1);
    // A piece that is kept moves nobody.
    assert_eq!(piece(&makings, provider.job("a"), 0, &one).unwrap(), [0]);
    assert_eq!(piece(&makings, provider.job("a"), 13, &one).unwrap(), [13]);
    assert_eq!(*lock(&provider.begins), [0, 12]);
}

#[test]
fn renditions_played_together_stay_and_one_left_for_another_goes() {
    let folder = Folder::new();
    let makings = folder.service(2);
    let provider = Provider::new(Behavior::Normal);
    let one = viewer("one", "a");
    let ask = |rendition: &str, beside: &str, at: usize| {
        let job = provider.rendition("a", rendition, &[beside]);
        piece(&makings, job, at, &one).unwrap()
    };
    ask("first", "second", 0);
    for at in 0..5 {
        ask("second", "first", at);
    }
    assert_eq!(running(&makings), 2);
    assert_eq!(*lock(&provider.begins), [0, 0]);
    // Neither of these is played with the one asked for.
    ask("third", "nothing", 0);
    assert_eq!(running(&makings), 1);
}

#[test]
fn places_just_left_are_waited_for() {
    let folder = Folder::new();
    let mut makings = folder.service(2);
    makings.timeout = Duration::from_secs(10);
    let provider = Provider::new(Behavior::Lingering);
    let one = viewer("one", "a");
    for (rendition, beside) in [("first", "second"), ("second", "first")] {
        let job = provider.rendition("a", rendition, &[beside]);
        assert_eq!(piece(&makings, job, 0, &one).unwrap(), [0]);
    }
    makings.leave("one");
    // Time for both to begin ending, and not to end.
    std::thread::sleep(Duration::from_millis(100));
    let third = provider.rendition("a", "third", &[]);
    assert_eq!(piece(&makings, third, 0, &one).unwrap(), [0]);
}

#[test]
fn a_start_moves_nobody_and_a_rendition_without_one_says_so() {
    let folder = Folder::new();
    let makings = folder.service(1);
    let started = Provider::new(Behavior::Started);
    let who = viewer("one", "a");
    assert_eq!(piece(&makings, started.job("a"), 12, &who).unwrap(), [12]);
    assert_eq!(
        makings
            .get(started.job("a"), PieceRequest::Start, &who, Instant::now())
            .unwrap(),
        b"s"
    );
    assert_eq!(piece(&makings, started.job("a"), 13, &who).unwrap(), [13]);
    assert_eq!(*lock(&started.begins), [12]);

    let folder = Folder::new();
    let makings = folder.service(1);
    let without = Provider::new(Behavior::Normal);
    let none = makings
        .get(without.job("b"), PieceRequest::Start, &who, Instant::now())
        .unwrap_err();
    assert_eq!(none.code(), "not_found", "{none}");
}

#[test]
fn a_signal_from_another_thread_can_arrive_before_wait_is_returned() {
    let folder = Folder::new();
    let makings = folder.service(1);
    let provider = Provider::new(Behavior::Wake);
    assert_eq!(
        piece(&makings, provider.job("wake"), 0, &viewer("one", "a")).unwrap(),
        [0]
    );
}

#[test]
fn a_provider_blocked_inside_next_loses_its_place_at_the_deadline() {
    let folder = Folder::new();
    let makings = folder.service(1);
    let (release, wait) = std::sync::mpsc::channel();
    let blocked = Provider::new(Behavior::Blocked(Arc::new(Mutex::new(wait))));
    let good = Provider::new(Behavior::Normal);
    let failed = piece(&makings, blocked.job("blocked"), 1, &viewer("one", "a"));
    let other = piece(&makings, good.job("good"), 0, &viewer("two", "b"));
    // The test releases the native call even when one of its assertions is about to fail.
    let _ = release.send(());
    assert_eq!(failed.unwrap_err(), ApiError::Busy(1));
    assert_eq!(other.unwrap(), [0]);
}

#[test]
fn a_full_node_answers_busy() {
    let folder = Folder::new();
    let makings = folder.service(1);
    makings.set_clock(Arc::new(|| 1_000));
    let provider = Provider::new(Behavior::Normal);
    assert_eq!(
        piece(&makings, provider.job("a"), 0, &viewer("one", "a")).unwrap(),
        [0]
    );
    makings.set_clock(Arc::new(|| 1_004));
    // Told to come back when the making there is will have gone unasked long enough to make room.
    let busy = piece(&makings, provider.job("b"), 0, &viewer("two", "b")).unwrap_err();
    assert_eq!(busy, ApiError::Busy(6));
    assert_eq!(busy.code(), "busy");
    assert_eq!(busy.status(), axum::http::StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(
        axum::response::IntoResponse::into_response(busy).headers()["retry-after"],
        "6"
    );
}

#[test]
fn a_person_takes_a_jobs_place_and_a_job_takes_none_of_theirs() {
    let folder = Folder::new();
    let makings = folder.service(1);
    makings.set_clock(Arc::new(|| 1_000));
    let provider = Provider::new(Behavior::Normal);
    let job = Viewer {
        behind: true,
        ..viewer("job:0", "a")
    };
    assert_eq!(piece(&makings, provider.job("a"), 0, &job).unwrap(), [0]);
    let person = viewer("one", "b");
    assert_eq!(piece(&makings, provider.job("b"), 0, &person).unwrap(), [0]);
    assert_eq!(running(&makings), 1);
    // However long the person's making goes unasked, it is not a job's to end.
    makings.set_clock(Arc::new(|| 1_020));
    let busy = piece(&makings, provider.job("c"), 0, &job).unwrap_err();
    assert!(matches!(busy, ApiError::Busy(_)), "{busy:?}");
    assert_eq!(running(&makings), 1);
}

#[test]
fn a_viewer_who_begins_another_item_frees_the_place_they_left() {
    let folder = Folder::new();
    let makings = folder.service(2);
    let provider = Provider::new(Behavior::Normal);
    let one = player("first", "ana", "a");
    assert_eq!(piece(&makings, provider.job("a"), 0, &one).unwrap(), [0]);
    makings.visit("ana", "a");
    makings.visit("somebody else", "b");
    assert_eq!(running(&makings), 1);
    makings.visit("ana", "b");
    assert_eq!(running(&makings), 0);
}

#[test]
fn a_full_node_takes_the_place_the_viewer_left_for_another_item() {
    let folder = Folder::new();
    let makings = folder.service(1);
    let provider = Provider::new(Behavior::Normal);
    assert_eq!(
        piece(&makings, provider.job("a"), 0, &viewer("one", "a")).unwrap(),
        [0]
    );
    assert_eq!(
        piece(&makings, provider.job("b"), 0, &viewer("one", "b")).unwrap(),
        [0]
    );
}

#[test]
fn two_players_of_one_account_do_not_end_each_other() {
    let folder = Folder::new();
    let makings = folder.service(2);
    let provider = Provider::new(Behavior::Normal);
    let one = player("first", "ana", "a");
    let two = player("second", "ana", "a");
    for at in 0..4_u8 {
        let place = usize::from(at);
        assert_eq!(
            piece(&makings, provider.job("a"), place, &one).unwrap(),
            [at]
        );
        assert_eq!(
            piece(&makings, provider.job("a"), place + 15, &two).unwrap(),
            [at + 15]
        );
    }
    assert_eq!(*lock(&provider.begins), [0, 15]);
}

#[test]
fn a_new_service_finds_the_piece_before_starting_the_provider() {
    let folder = Folder::new();
    let provider = Provider::new(Behavior::Normal);
    let who = viewer("one", "a");
    assert_eq!(
        piece(&folder.service(1), provider.job("a"), 3, &who).unwrap(),
        [3]
    );
    assert_eq!(
        piece(&folder.service(1), provider.job("a"), 3, &who).unwrap(),
        [3]
    );
    assert_eq!(provider.calls.load(Ordering::Acquire), 1);
}

#[test]
fn a_finished_making_of_a_varying_offer_is_found_while_it_is_watched() {
    let folder = Folder::new();
    let makings = folder.service(1);
    let provider = Provider::new(Behavior::Normal);
    let who = viewer("one", "a");
    let job = || {
        let mut job = provider.job("a");
        job.varies = true;
        // Short enough that all of them are made without being asked for.
        for (at, piece) in job.pieces.iter_mut().enumerate() {
            piece.start_ms = at as u64;
            piece.length_ms = 1;
        }
        job
    };
    assert_eq!(piece(&makings, job(), 0, &who).unwrap(), [0]);
    let until = Instant::now() + Duration::from_secs(5);
    while running(&makings) > 0 {
        assert!(Instant::now() < until, "the making did not finish");
        std::thread::sleep(Duration::from_millis(5));
    }
    // Longer unasked than a making that was stopped is remembered for.
    for live in &lock(&makings.running).live {
        lock(&live.shared.state).asked = live.shared.now() - ROOM_S as i64 - 1;
    }
    assert_eq!(piece(&makings, job(), 1, &who).unwrap(), [1]);
    assert_eq!(*lock(&provider.begins), [0]);
}
