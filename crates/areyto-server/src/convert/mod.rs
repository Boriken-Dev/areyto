//! Films and sound converted as they are watched, in segments a playlist lists before anything is converted.
//!
//! [`Conversions`] is a node's: the engines among its plugins, asked in the background what they can do; what is
//! known of each item's file; the segments made ([`cache`]); and the conversions running. A segment is answered from
//! the cache, else by the conversion of its item and way that reaches it soon, else by one begun there. One conversion
//! serves everybody who watches the same way at about the same place; it runs a bounded way ahead of them, and ends
//! when nobody asked for a while. What is made of an item, and how a way is named, is in [`ways`].

use alloc::collections::VecDeque;
use alloc::sync::{Arc, Weak};
use core::time::Duration;
use std::path::Path;
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError, RwLock};
use std::thread::JoinHandle;
use std::time::Instant;

use areyto_api::guatiao::Value;
use areyto_api::playback::PlaybackAsk;
use areyto_api::shape::structure;
use areyto_core::Item;
use areyto_core::playback::{Chosen, Ways};
use areyto_core::registry::Providers;
use cibucan::Step;
use cibucan_kit::slice::{self, SliceError};
use cibucan_media::{Abilities, edges};
use sha2::{Digest as _, Sha256};

use crate::config::Convert;
use crate::plugins::BuiltEngine;
use crate::signins::{Clock, system_clock};

extern crate alloc;

pub mod cache;
pub mod reader;
pub mod run;
pub mod ways;

use cache::Cache;
use reader::{Opener, Reader};
use run::{Shared, Work};
use ways::{Facts, Made, Recipe};

/// How long after the last segment was asked for a conversion ends, in seconds.
pub const IDLE_S: i64 = 30;
/// How long nobody asked a conversion before it makes room for another, in seconds.
pub const ROOM_S: i64 = 10;
/// How many segments a conversion may still have to make before one is waited for rather than begun at.
pub const REACH: usize = 3;
/// How long a segment is waited for.
pub const WAIT: Duration = Duration::from_secs(60);
/// How often the conversions are looked over while any runs.
const LOOKED_OVER: Duration = Duration::from_millis(250);
/// How many files' facts are kept.
const FACTS: usize = 64;
/// How long a file's stamp, once asked, stands, in seconds.
const STAMP_S: i64 = 5;
/// What the cache's keys are made for: raised when the same way is made another way, so nothing older is taken.
const MADE_AS: &str = "areyto/segments/1";

/// Why there is no segment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NoSegment {
    /// The item has no such way, or the way no such segment.
    NotFound(String),
    /// As many conversions run as may; ask again after so many seconds.
    Busy(u64),
    /// The source or the engine failed, in words.
    Failed(String),
}

/// An engine and what it said it can do.
struct Engine {
    step: Arc<dyn Step>,
    abilities: Abilities,
}

/// The engines as last built, and what they said once asked.
#[derive(Default)]
struct Engines {
    /// What each was built from: asked again only when that changes.
    from: Vec<(String, Option<Value>)>,
    /// `None` while they are being asked.
    known: Option<Arc<Vec<Engine>>>,
    /// Counts the times they were asked, so an answer that comes late is told from the last.
    asked: u64,
}

/// What a file's index said, or why it cannot be converted from.
type Known = Arc<Result<Facts, String>>;

#[derive(Default)]
struct Files {
    /// Each file's stamp as its source last said, by item.
    stamps: VecDeque<(String, i64, String)>,
    /// What was read of each file, by item and stamp.
    facts: VecDeque<(String, Known)>,
}

/// Somebody who watches: who, and the item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Viewer {
    /// Their session, or their ticket where there is none: what a player that moves elsewhere is known by.
    pub who: String,
    /// The item they watch.
    pub item: String,
}

struct Live {
    key: String,
    first: usize,
    viewers: Vec<Viewer>,
    /// When a segment of it was last asked for, or when it failed, by the node's clock.
    asked: i64,
    shared: Arc<Shared>,
}

impl Live {
    fn ended(&self) -> bool {
        self.shared.state().ended.is_some()
    }
}

#[derive(Default)]
struct Running {
    live: Vec<Live>,
    threads: Vec<JoinHandle<()>>,
    /// Whether the thread that looks them over runs.
    watched: bool,
}

/// An item as a request names it, with what serves its bytes.
#[derive(Debug, Clone, Copy)]
pub struct Subject<'a> {
    /// The item.
    pub item: &'a Item,
    /// The providers its source is among.
    pub providers: &'a Providers,
}

/// A way of an item, ready to be listed and made.
pub struct Offer {
    made: Made,
    key: String,
    step: Arc<dyn Step>,
}

impl core::fmt::Debug for Offer {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Offer")
            .field("made", &self.made)
            .field("key", &self.key)
            .finish_non_exhaustive()
    }
}

/// A node's conversions.
pub struct Conversions {
    /// The node's own handle on this, for its threads.
    me: Weak<Conversions>,
    settings: Convert,
    cache: Arc<Cache>,
    clock: RwLock<Clock>,
    engines: Mutex<Engines>,
    /// Told when the engines answered.
    answered: Condvar,
    files: Mutex<Files>,
    running: Mutex<Running>,
    /// Told when there is something to look over, and when this ends.
    look: Condvar,
}

impl core::fmt::Debug for Conversions {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Conversions")
            .field("settings", &self.settings)
            .field("running", &self.running())
            .finish_non_exhaustive()
    }
}

fn unpoisoned<T>(lock: &Mutex<T>) -> MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Conversions {
    /// A node's conversions, their segments kept in `folder`.
    ///
    /// # Errors
    ///
    /// When the folder can be neither made nor read.
    pub fn new(settings: Convert, folder: &Path) -> std::io::Result<Arc<Conversions>> {
        let cache = Cache::open(folder, settings.cache_mb.saturating_mul(1024 * 1024))?;
        Ok(Arc::new_cyclic(|me| Conversions {
            me: me.clone(),
            settings,
            cache: Arc::new(cache),
            clock: RwLock::new(system_clock()),
            engines: Mutex::default(),
            answered: Condvar::new(),
            files: Mutex::default(),
            running: Mutex::default(),
            look: Condvar::new(),
        }))
    }

    /// Judges who still watches by `clock` from now on: a test's, which it moves itself.
    pub fn set_clock(&self, clock: Clock) {
        *self.clock.write().unwrap_or_else(PoisonError::into_inner) = clock;
    }

    fn now(&self) -> i64 {
        (self.clock.read().unwrap_or_else(PoisonError::into_inner))()
    }

    /// The engines are now `built`: each is asked what it can do on a thread of its own, since one that proves its
    /// devices takes seconds, and no request waits for it. Those built from the same settings as before are kept as
    /// they answered.
    pub fn set_engines(&self, built: &[BuiltEngine]) {
        if !self.settings.enabled {
            return;
        }
        let from: Vec<(String, Option<Value>)> = built
            .iter()
            .map(|engine| (engine.id.clone(), engine.settings.clone()))
            .collect();
        let asked = {
            let mut engines = unpoisoned(&self.engines);
            if engines.asked > 0 && engines.from == from {
                return;
            }
            engines.from = from;
            engines.asked += 1;
            engines.known = None;
            engines.asked
        };
        let steps: Vec<(String, Arc<dyn Step>)> = built
            .iter()
            .map(|engine| (engine.id.clone(), Arc::clone(&engine.step)))
            .collect();
        let me = self.me.clone();
        let ask = move || {
            let known = steps
                .into_iter()
                .filter_map(|(id, step)| match step.edges() {
                    Ok(edges) => {
                        if let Some(why) = &edges.why {
                            eprintln!("areyto: {id} converts nothing: {why}");
                        }
                        let abilities = edges::abilities_of(&edges);
                        Some(Engine { step, abilities })
                    }
                    Err(why) => {
                        eprintln!("areyto: {id} converts nothing: {}", why.message());
                        None
                    }
                })
                .collect();
            if let Some(me) = me.upgrade() {
                let mut engines = unpoisoned(&me.engines);
                if engines.asked == asked {
                    engines.known = Some(Arc::new(known));
                }
                drop(engines);
                me.answered.notify_all();
            }
        };
        let started = std::thread::Builder::new()
            .name("areyto-engines".to_string())
            .spawn(ask);
        if let Err(why) = started {
            eprintln!("areyto: the converters could not be asked what they do: {why}");
        }
    }

    /// Waits until the engines have said what they can do, for at most `most`; whether they have.
    pub fn wait_for_engines(&self, most: Duration) -> bool {
        let engines = unpoisoned(&self.engines);
        let (engines, _) = self
            .answered
            .wait_timeout_while(engines, most, |engines| engines.known.is_none())
            .unwrap_or_else(PoisonError::into_inner);
        engines.known.is_some()
    }

    fn known(&self) -> Option<Arc<Vec<Engine>>> {
        unpoisoned(&self.engines).known.clone()
    }

    /// What each engine at hand can do; none while they are being asked.
    pub fn abilities(&self) -> Vec<Abilities> {
        self.known().map_or_else(Vec::new, |engines| {
            engines.iter().map(|e| e.abilities.clone()).collect()
        })
    }

    /// The stamp of `subject`'s file as its source says now, else as the catalog last read it.
    fn stamp(&self, subject: Subject<'_>) -> Option<String> {
        let source = subject.item.source.as_ref()?;
        let id = &subject.item.id;
        let now = self.now();
        {
            let files = unpoisoned(&self.files);
            let found = files.stamps.iter().find(|(item, _, _)| item == id);
            if let Some((_, at, stamp)) = found
                && (0..STAMP_S).contains(&(now - at))
            {
                return Some(stamp.clone());
            }
        }
        let stamp = subject
            .providers
            .source(&source.source)
            .and_then(|s| s.provider.stat(&source.key).ok())
            .map_or_else(|| source.stamp.clone(), |entry| entry.stamp);
        let mut files = unpoisoned(&self.files);
        files.stamps.retain(|(item, _, _)| item != id);
        files.stamps.push_front((id.clone(), now, stamp.clone()));
        files.stamps.truncate(FACTS);
        Some(stamp)
    }

    /// What the index of `subject`'s file says, read once for each stamp.
    fn facts(&self, subject: Subject<'_>, stamp: &str) -> Known {
        let name = format!("{stamp}\n{}", subject.item.id);
        if let Some((_, known)) = unpoisoned(&self.files)
            .facts
            .iter()
            .find(|(n, _)| *n == name)
        {
            return Arc::clone(known);
        }
        let read = opener(subject)
            .and_then(|open| Reader::new(open).map_err(|why| (why.to_string(), true)))
            .and_then(facts_of);
        let (known, passing) = match read {
            Ok(facts) => (Ok(facts), false),
            Err((why, passing)) => (Err(why), passing),
        };
        let known = Arc::new(known);
        // A source that cannot be read now may be in a moment.
        if !passing {
            let mut files = unpoisoned(&self.files);
            files.facts.push_front((name, Arc::clone(&known)));
            files.facts.truncate(FACTS);
        }
        known
    }

    /// Every way this node can give `subject`, of its `chosen` tracks, to a client that asks `ask`; none for an item
    /// that is neither film nor sound.
    pub fn ways(&self, subject: Subject<'_>, chosen: Chosen, ask: &PlaybackAsk) -> Ways {
        let because = |why: &str| Ways {
            why: Some(why.to_string()),
            ..Ways::default()
        };
        let item = subject.item;
        if item.part_of.is_some()
            || item.shape.structure != structure::STREAM
            || !ways::concerns(item)
        {
            return Ways::default();
        }
        if !self.settings.enabled {
            return because("this node is set to convert nothing");
        }
        if let Some(why) = ways::unknown(item, chosen) {
            return because(&why);
        }
        let Some(engines) = self.known() else {
            return because(
                "what this node converts is still being found out; ask again in a moment",
            );
        };
        if engines.iter().all(|e| e.abilities.abilities.is_empty()) {
            return because("this node has no converter");
        }
        let Some(stamp) = self.stamp(subject) else {
            return Ways::default();
        };
        match &*self.facts(subject, &stamp) {
            Ok(facts) => {
                let abilities: Vec<Abilities> =
                    engines.iter().map(|e| e.abilities.clone()).collect();
                ways::offered(item, facts, &abilities, chosen, ask)
            }
            Err(why) => because(why),
        }
    }

    /// The way of `subject` named `way`, when its plan has it.
    ///
    /// # Errors
    ///
    /// [`NoSegment::NotFound`] for any other; [`NoSegment::Failed`] when its file cannot be read.
    pub fn offer(&self, subject: Subject<'_>, way: &str) -> Result<Offer, NoSegment> {
        let none = || NoSegment::NotFound(format!("way {way} of this item"));
        let recipe = Recipe::parse(way).ok_or_else(none)?;
        if !self.settings.enabled || subject.item.part_of.is_some() {
            return Err(none());
        }
        let engines = self.known().ok_or(NoSegment::Busy(1))?;
        let stamp = self.stamp(subject).ok_or_else(none)?;
        let known = self.facts(subject, &stamp);
        let facts = known
            .as_ref()
            .as_ref()
            .map_err(|why| NoSegment::Failed(why.clone()))?;
        let abilities: Vec<Abilities> = engines.iter().map(|e| e.abilities.clone()).collect();
        let mut made = ways::make(subject.item, facts, &abilities, &recipe).ok_or_else(none)?;
        if made.way.id != way {
            return Err(none());
        }
        let encodes = recipe.picture.is_some_and(|p| p.encoded);
        made.spec.device = match (&self.settings.device, encodes) {
            (Some(device), true) => Some(device.clone()),
            (Some(_), false) => Some("software".to_string()),
            (None, _) => None,
        };
        let step = Arc::clone(&engines.get(made.engine).ok_or_else(none)?.step);
        let mut digest = Sha256::new();
        for part in [MADE_AS, &subject.item.id, &stamp, way] {
            digest.update((part.len() as u64).to_le_bytes());
            digest.update(part);
        }
        let key = digest.finalize()[..16]
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        Ok(Offer { made, key, step })
    }

    /// Segment `number` of `offer`, for `viewer`: kept, or made now. It blocks until it is there: never call it on an
    /// async worker.
    ///
    /// # Errors
    ///
    /// [`NoSegment`].
    pub fn segment(
        &self,
        subject: Subject<'_>,
        offer: &Offer,
        number: usize,
        viewer: &Viewer,
    ) -> Result<Vec<u8>, NoSegment> {
        if number >= offer.made.segments.len() {
            return Err(NoSegment::NotFound(format!("segment {number}")));
        }
        let until = Instant::now() + WAIT;
        loop {
            let found = self.reaching(&offer.key, number, viewer);
            if let Some(bytes) = self.cache.get(&offer.key, number) {
                return Ok(bytes);
            }
            let shared = match found {
                Some(shared) => shared,
                None => self.begin(subject, offer, number, viewer)?,
            };
            let left = until.saturating_duration_since(Instant::now());
            let (state, waited) = shared
                .moved
                .wait_timeout_while(shared.state(), left, |state| {
                    state.made <= number && state.ended.is_none() && !state.closed
                })
                .unwrap_or_else(PoisonError::into_inner);
            if state.made <= number
                && let Some(Err(why)) = &state.ended
            {
                return Err(NoSegment::Failed(why.clone()));
            }
            if waited.timed_out() {
                return Err(NoSegment::Busy(5));
            }
        }
    }

    /// The conversion of `key` that has made or soon makes segment `number`, now asked for by `viewer`.
    fn reaching(&self, key: &str, number: usize, viewer: &Viewer) -> Option<Arc<Shared>> {
        let now = self.now();
        let mut running = unpoisoned(&self.running);
        let at = running.live.iter().position(|live| {
            let state = live.shared.state();
            live.key == key
                && live.first <= number
                && number <= state.made + REACH
                && !state.closed
                && !(matches!(state.ended, Some(Ok(()))))
        })?;
        // Who watches this one has left any other of the item.
        for (other, live) in running.live.iter_mut().enumerate() {
            if other != at {
                live.viewers.retain(|v| v != viewer);
            }
        }
        let live = &mut running.live[at];
        if !live.ended() {
            live.asked = now;
        }
        if !live.viewers.contains(viewer) {
            live.viewers.push(viewer.clone());
        }
        live.shared.want(number);
        let shared = Arc::clone(&live.shared);
        running.close(|live| live.viewers.is_empty());
        // Made and gone from the cache since, it is made again.
        let gone = number < shared.state().made && !self.cache.has(key, number);
        (!gone).then_some(shared)
    }

    /// Begins a conversion of `offer` at segment `number` for `viewer`, who leaves any other of the item.
    fn begin(
        &self,
        subject: Subject<'_>,
        offer: &Offer,
        number: usize,
        viewer: &Viewer,
    ) -> Result<Arc<Shared>, NoSegment> {
        let open = opener(subject).map_err(|(why, _)| NoSegment::Failed(why))?;
        let now = self.now();
        let mut running = unpoisoned(&self.running);
        // Somebody else may have begun it since.
        let same = running.live.iter().find(|live| {
            let state = live.shared.state();
            live.key == offer.key && live.first == number && !state.closed && state.ended.is_none()
        });
        if let Some(live) = same
            && live.shared.state().made <= number
        {
            return Ok(Arc::clone(&live.shared));
        }
        for live in &mut running.live {
            live.viewers.retain(|v| v != viewer);
        }
        running.close(|live| live.viewers.is_empty());
        let busy = running.live.iter().filter(|live| !live.ended()).count();
        if busy >= self.settings.at_once() {
            let quiet = running
                .live
                .iter()
                .filter(|live| !live.ended())
                .min_by_key(|live| live.asked)
                .map(|live| (live.asked, Arc::clone(&live.shared)));
            match quiet {
                Some((asked, shared)) if now - asked >= ROOM_S => {
                    running.close(|live| Arc::ptr_eq(&live.shared, &shared));
                }
                Some((asked, _)) => {
                    let left = u64::try_from(ROOM_S - (now - asked)).unwrap_or(1);
                    return Err(NoSegment::Busy(left.max(1)));
                }
                None => {}
            }
        }
        let shared = Arc::new(Shared::new(number));
        let work = Work {
            key: offer.key.clone(),
            spec: offer.made.spec.clone(),
            step: Arc::clone(&offer.step),
            ability: offer.made.ability,
            segments: offer.made.segments.clone(),
            handed_on: offer.made.handed_on,
            open: Box::new(move || Reader::new(open)),
        };
        let said = format!(
            "item {} ({})",
            crate::api::item_ref(&subject.item.id),
            offer.made.way.id
        );
        let (told, cache) = (Arc::clone(&shared), Arc::clone(&self.cache));
        let thread = std::thread::Builder::new()
            .name("areyto-convert".to_string())
            .spawn(move || run::convert(work, number, &told, &cache, &said))
            .map_err(|why| NoSegment::Failed(format!("no conversion could be begun: {why}")))?;
        running.threads.push(thread);
        running.live.push(Live {
            key: offer.key.clone(),
            first: number,
            viewers: vec![viewer.clone()],
            asked: now,
            shared: Arc::clone(&shared),
        });
        if !running.watched {
            running.watched = true;
            let me = self.me.clone();
            let watching = std::thread::Builder::new()
                .name("areyto-conversions".to_string())
                .spawn(move || while me.upgrade().is_some_and(|me| me.look_over()) {});
            if watching.is_err() {
                running.watched = false;
            }
        }
        Ok(shared)
    }

    /// Ends the conversions nobody watches, after a moment; whether any is left to look over.
    fn look_over(&self) -> bool {
        let running = unpoisoned(&self.running);
        let (mut running, _) = self
            .look
            .wait_timeout(running, LOOKED_OVER)
            .unwrap_or_else(PoisonError::into_inner);
        let now = self.now();
        running.close(|live| match &live.shared.state().ended {
            // All of it is in the cache.
            Some(Ok(())) => true,
            // A failure is told to who asks again at once, and tried again after.
            Some(Err(_)) => now - live.asked >= ROOM_S,
            None => now - live.asked >= IDLE_S,
        });
        let (over, still): (Vec<_>, Vec<_>) = core::mem::take(&mut running.threads)
            .into_iter()
            .partition(JoinHandle::is_finished);
        running.threads = still;
        running.watched = !running.live.is_empty() || !running.threads.is_empty();
        let watched = running.watched;
        drop(running);
        for thread in over {
            let _ = thread.join();
        }
        watched
    }

    /// How many conversions run now, those told to end and not yet over with them.
    pub fn running(&self) -> usize {
        unpoisoned(&self.running)
            .threads
            .iter()
            .filter(|thread| !thread.is_finished())
            .count()
    }
}

impl Running {
    /// Ends the conversions `over` says.
    fn close(&mut self, over: impl Fn(&Live) -> bool) {
        self.live.retain(|live| {
            let ends = over(live);
            if ends {
                live.shared.close();
            }
            !ends
        });
    }
}

impl Drop for Conversions {
    fn drop(&mut self) {
        let threads = {
            let mut running = unpoisoned(&self.running);
            running.close(|_| true);
            core::mem::take(&mut running.threads)
        };
        self.look.notify_all();
        for thread in threads {
            let _ = thread.join();
        }
    }
}

impl Offer {
    /// The playlist: the whole item, each segment with its length, whether or not any was made.
    pub fn playlist(&self) -> String {
        use core::fmt::Write as _;
        let longest = self
            .made
            .segments
            .iter()
            .map(|(_, length)| length.div_ceil(1_000))
            .max()
            .unwrap_or(1);
        let mut out = format!(
            "#EXTM3U\n#EXT-X-VERSION:6\n#EXT-X-TARGETDURATION:{longest}\n#EXT-X-MEDIA-SEQUENCE:0\n\
             #EXT-X-PLAYLIST-TYPE:VOD\n#EXT-X-INDEPENDENT-SEGMENTS\n"
        );
        for (number, (_, length)) in self.made.segments.iter().enumerate() {
            let _ = write!(
                out,
                "#EXTINF:{}.{:03},\n{number}.ts\n",
                length / 1_000,
                length % 1_000
            );
        }
        out.push_str("#EXT-X-ENDLIST\n");
        out
    }
}

/// What opens `subject`'s bytes, or why nothing does and whether that may pass.
fn opener(subject: Subject<'_>) -> Result<Opener, (String, bool)> {
    let reference = subject
        .item
        .source
        .as_ref()
        .ok_or_else(|| ("it has no bytes of its own".to_string(), false))?;
    let source = subject.providers.source(&reference.source).ok_or_else(|| {
        (
            format!("its source '{}' is not here", reference.source),
            true,
        )
    })?;
    let (provider, key) = (Arc::clone(&source.provider), reference.key.clone());
    Ok(Box::new(move |at| provider.open(&key, at)))
}

/// Reads a file's index: which container it is and where it can be begun.
fn facts_of(mut reader: Reader) -> Result<Facts, (String, bool)> {
    use std::io::{Read as _, Seek as _, SeekFrom};
    let passing = |why: std::io::Error| (format!("it could not be read: {why}"), true);
    let mut head = [0; 4];
    let size = reader.size();
    let got = reader.read(&mut head).map_err(passing)?;
    reader.seek(SeekFrom::Start(0)).map_err(passing)?;
    // An EBML header; whatever else a slice is made of is an MP4.
    let container = match head[..got] == [0x1a, 0x45, 0xdf, 0xa3] {
        true => "video/x-matroska",
        false => "video/mp4",
    };
    match slice::places(reader) {
        Ok(places) => Ok(Facts {
            container,
            places,
            size,
        }),
        Err(SliceError::Io(why)) => Err(passing(why)),
        Err(_) => Err((
            "its file cannot be begun part of the way through, so nothing is converted from it"
                .to_string(),
            false,
        )),
    }
}
