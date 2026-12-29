//! A film's subtitle tracks, each given a stretch at a time as what shows on the screen.
//!
//! A unit holds everything shown during its stretch, so it stands alone: before the first of its screens nothing
//! shows, and from a screen's time on that screen does, until the next one or its end. The film is read from a little
//! before the stretch, since a screen already showing is not said again, to a little past it.

use alloc::sync::Arc;
use core::time::Duration;
use std::io::Read;
use std::sync::{Condvar, Mutex, PoisonError};
use std::time::Instant;

use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::guatiao::value::wire;
use areyto_api::guatiao::{FromValue, Map, Schema, Status, ToValue, Value};
use areyto_api::kinds::output::{
    Engine, Lent, Measure, Offer, Offers, OutputAsk, OutputInfo, OutputItem, Wanted, given, is_key,
};
use areyto_api::playback::{how, seek};
use areyto_api::shape::{self, Track, detail};
use areyto_api::{ByteStream, codecs, error, formats};
use areyto_kit::Memory;
use cibucan::model::{Described, Open};
use cibucan::{BYTES, RunHandle, Slots};
use cibucan_kit::slice;
use cibucan_media::cues::{CueDescription, CueScreen, content};
use sha2::{Digest as _, Sha256};

use crate::file::{self, File, Sliceable};
use crate::page::{Tag, tags};
use crate::ways::{LONGEST_MS, Own};

extern crate alloc;

/// The media type of a unit's bytes: a [`Stretch`] as a map in guatiao's wire encoding.
pub const FORMAT: &str = "application/vnd.areyto.cues";

/// How long a unit is, in milliseconds; the last is shorter.
pub const UNIT_MS: u64 = 30_000;
/// How long before its stretch a unit's reading begins.
const LEAD_MS: u64 = 10_000;
/// How far past its stretch the film is read at most, for the screen that says nothing more comes.
const TAIL_MS: u64 = 5_000;
/// The most of a subtitle file beside the film.
const FILE_BYTES: u64 = 16 * 1024 * 1024;
/// The most the screens of one unit may hold.
const UNIT_BYTES: usize = 32 * 1024 * 1024;
/// The most screens one unit holds, and the most a reading passes through.
const SCREENS: usize = 10_000;
const PASSED: usize = 100_000;
/// How long one unit may take, and how long an engine may move nothing.
const DEADLINE: Duration = Duration::from_secs(120);
const SILENT: Duration = Duration::from_secs(40);
/// How far outside the film a time may be before it is taken for nonsense.
const SLACK_MS: i64 = 60_000;
/// The most of a text kept: a measure's, a line's, the lines of a screen and the runs of a line.
const NAME_CHARS: usize = 200;
const LINE_CHARS: usize = 2_000;
const LINES: usize = 100;
const SPANS: usize = 100;
/// The bytes offered to an engine at a time, and the units at a time.
const CHUNK: usize = 64 * 1024;
const SLOTS: usize = 4;

/// One screen of a stretch.
#[derive(Debug, Clone, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Shown {
    /// When it begins to show, on the film's clock.
    pub at_ms: u64,
    /// When it stops, where that is known; else it shows until the next screen.
    pub end_ms: Option<u64>,
    /// What shows: no line and no picture clears the screen. Its `time_out` is folded into `end_ms`.
    pub screen: CueScreen,
}

/// What a unit's bytes hold.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Stretch {
    /// Where the stretch begins, on the film's clock.
    pub from_ms: u64,
    /// Where it ends.
    pub to_ms: u64,
    /// What shows during it, in order. The first may have begun before it.
    #[map(default)]
    pub screens: Vec<Shown>,
}

impl Stretch {
    /// A unit's bytes, read; `None` when they are not a stretch.
    pub fn of(bytes: &[u8]) -> Option<Stretch> {
        wire::decode_as(bytes).ok()
    }
}

const MEASURES: [(&str, &str); 7] = [
    ("track", "Track"),
    ("language", "Language"),
    ("name", "Name"),
    ("forced", "Forced"),
    ("hearing_impaired", "For the hard of hearing"),
    ("default", "Default"),
    ("content", "Content"),
];

/// Describes one provider of subtitle stretches.
pub fn describe(id: &str, title: &str, takes: &str) -> OutputInfo {
    OutputInfo {
        id: id.to_string(),
        title: title.to_string(),
        takes: vec![takes.to_string()],
        gives: vec![FORMAT.to_string()],
        accompanies: true,
        measures: MEASURES
            .iter()
            .map(|(id, title)| Measure {
                id: (*id).to_string(),
                title: (*title).to_string(),
                unit: None,
            })
            .collect(),
        ..OutputInfo::default()
    }
}

/// Where a subtitle track is.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Place {
    /// In the film: its place among the subtitle tracks the catalog knows, and among those an engine counts.
    Inside { track: u32, counted: u32 },
    /// A file beside the film.
    Beside { name: String },
}

/// One subtitle track of a film, as the catalog tells.
#[derive(Debug, Clone)]
struct Subtitle {
    place: Place,
    codec: Option<String>,
    language: Option<String>,
    name: Option<String>,
    forced: bool,
    hearing_impaired: bool,
    default: bool,
}

impl Subtitle {
    fn called(&self) -> String {
        match &self.place {
            Place::Inside { track, .. } => format!("subtitle track {}", track + 1),
            Place::Beside { name } => bounded(name),
        }
    }
}

/// `text` as one line of bounded length.
fn bounded(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(NAME_CHARS)
        .collect()
}

fn text_of(track: &Track, key: &str) -> Option<String> {
    let value = track.detail.get(key)?;
    let text = bounded(&String::from_value(value).ok()?);
    (!text.is_empty()).then_some(text)
}

fn marked(track: &Track, key: &str) -> bool {
    track
        .detail
        .get(key)
        .is_some_and(|value| bool::from_value(value).unwrap_or(false))
}

/// The film's subtitle tracks, those inside it first.
fn subtitles(item: &OutputItem) -> Vec<Subtitle> {
    let mut found = Vec::new();
    // An MP4 lists its chapter titles as a text track with no codec, which an engine does not count.
    let mp4 = item
        .format
        .as_deref()
        .is_some_and(|format| format.ends_with("/mp4") || format.ends_with("/quicktime"));
    let tracks = item.shape.stream.iter().flat_map(|stream| &stream.tracks);
    let mut counted = 0;
    for (number, track) in (0u32..).zip(tracks.filter(|track| track.kind == shape::track::SUBTITLE))
    {
        if mp4 && track.codec.is_none() {
            continue;
        }
        found.push(Subtitle {
            place: Place::Inside {
                track: number,
                counted,
            },
            codec: track.codec.clone(),
            language: text_of(track, detail::LANGUAGE).filter(|language| language != "und"),
            name: text_of(track, detail::NAME),
            forced: marked(track, detail::FORCED),
            hearing_impaired: false,
            default: marked(track, detail::DEFAULT),
        });
        counted += 1;
    }
    for name in &item.beside {
        let Some((stem, extension)) = name.rsplit_once('.') else {
            continue;
        };
        let Some(codec) = codecs::subtitle_file(extension) else {
            continue;
        };
        let mut subtitle = Subtitle {
            place: Place::Beside { name: name.clone() },
            codec: Some(codec.to_string()),
            language: None,
            name: None,
            forced: false,
            hearing_impaired: false,
            default: false,
        };
        for tag in tags(stem) {
            match tag {
                Tag::Forced => subtitle.forced = true,
                Tag::Default => subtitle.default = true,
                Tag::Hearing => subtitle.hearing_impaired = true,
                Tag::Language(language) => subtitle.language = Some(language),
            }
        }
        found.push(subtitle);
    }
    found
}

/// The names an engine may give the codec the catalog calls `codec`.
fn engine_names(codec: &str) -> Vec<&str> {
    match codec {
        "pgs" => vec!["hdmv_pgs_subtitle"],
        "vobsub" => vec!["dvd_subtitle"],
        "dvb" | "s_dvbsub" => vec!["dvb_subtitle"],
        "tx3g" => vec!["mov_text"],
        "ssa" => vec!["ssa", "ass"],
        other => vec![other],
    }
}

fn holds(codec: &str) -> Option<&'static str> {
    match codec {
        "pgs" | "vobsub" | "dvb" | "s_dvbsub" => Some(content::PICTURES),
        "subrip" | "ass" | "ssa" | "webvtt" | "tx3g" | "mov_text" => Some(content::TEXT),
        _ => None,
    }
}

/// An engine that reads a track of a container into screens, and the codecs it says it reads (none: it does not say).
struct Reader {
    engine: String,
    codecs: Option<Vec<String>>,
}

impl Reader {
    fn among(engines: &[Engine]) -> Option<Reader> {
        engines.iter().find_map(|engine| {
            let edges = &engine.edges.edges;
            let cues = edges.iter().find(|edge| edge.name == "cues")?;
            edges.iter().find(|edge| edge.name == "split")?;
            let codecs = cues
                .takes
                .first()
                .and_then(|input| input.accepts.iter().find(|limit| limit.property == "codec"))
                .and_then(|limit| Vec::<String>::from_value(&limit.value).ok());
            Some(Reader {
                engine: engine.id.clone(),
                codecs,
            })
        })
    }

    /// Why `subtitle` cannot be read here, in words; `None` when it can.
    fn refuses(&self, subtitle: &Subtitle) -> Option<String> {
        let called = subtitle.called();
        let Some(codec) = subtitle.codec.as_deref() else {
            return Some(format!("{called}: what it is coded as is not known"));
        };
        // A VobSub beside a film is two files, and an engine is given one stream.
        if codec == "vobsub" && matches!(subtitle.place, Place::Beside { .. }) {
            return Some(format!("{called}: VobSub in files of its own is not read"));
        }
        let read = self.codecs.as_ref().is_none_or(|codecs| {
            engine_names(codec)
                .iter()
                .any(|name| codecs.iter().any(|read| read == name))
        });
        (!read).then(|| {
            let shown = codecs::shown(codec).map_or_else(|| bounded(codec), str::to_string);
            format!("{called}: this node's engine does not read {shown}")
        })
    }
}

/// Names a track of this item. Bump the version when the same key would give other bytes.
fn key(item: &OutputItem, subtitle: &Subtitle) -> String {
    let (prefix, which) = match &subtitle.place {
        Place::Inside { track, .. } => (format!("t{track}"), track.to_string()),
        Place::Beside { name } => ("f".to_string(), name.clone()),
    };
    let mut hash = Sha256::new();
    for field in [
        "areyto/cues/1",
        &item.id,
        &prefix,
        &which,
        subtitle.codec.as_deref().unwrap_or_default(),
    ] {
        hash.update((field.len() as u64).to_le_bytes());
        hash.update(field.as_bytes());
    }
    let suffix: String = hash.finalize()[..8]
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    format!("{prefix}.{suffix}")
}

fn supported(item: &OutputItem, content_type: &str) -> bool {
    item.content_type == content_type && item.shape.structure == shape::structure::STREAM
}

fn length_ms(item: &OutputItem) -> Option<u64> {
    item.shape
        .stream
        .as_ref()
        .and_then(|stream| stream.duration_ms)
        .filter(|ms| *ms > 0)
}

fn offer(item: &OutputItem, subtitle: &Subtitle, units: u64, played: bool) -> Offer {
    let mut measures = Map::new();
    if let Place::Inside { track, .. } = subtitle.place {
        measures.set("track", u64::from(track));
    }
    if let Some(language) = &subtitle.language {
        measures.set("language", Value::from(language.as_str()));
    }
    if let Some(name) = &subtitle.name {
        measures.set("name", Value::from(name.as_str()));
    }
    for (mark, set) in [
        ("forced", subtitle.forced),
        ("hearing_impaired", subtitle.hearing_impaired),
        ("default", subtitle.default),
    ] {
        if set {
            measures.set(mark, true);
        }
    }
    if let Some(content) = subtitle.codec.as_deref().and_then(holds) {
        measures.set("content", Value::from(content));
    }
    Offer {
        key: key(item, subtitle),
        format: FORMAT.to_string(),
        how: how::CONVERTED.to_string(),
        played,
        measures,
        seek: Some(seek::UNITS.to_string()),
        given: given::UNITS.to_string(),
        units: Some(units),
        beside: match &subtitle.place {
            Place::Beside { name } => Some(name.clone()),
            Place::Inside { .. } => None,
        },
        ..Offer::default()
    }
}

/// Why the film's own tracks cannot be read a stretch at a time, or how long the film is as its file says.
fn readable(lent: &mut dyn Lent) -> Result<Option<u64>, String> {
    let cannot = || {
        "its file cannot be read part of the way through, so the subtitles in it are not given"
            .to_string()
    };
    match file::facts(lent) {
        // A stretch of a film is read through the kit's slicer, which reads Matroska and MP4.
        Ok(facts) if !facts.own.sliced() => Err(cannot()),
        Ok(facts) => Ok(facts.places.duration_ms.filter(|ms| *ms <= LONGEST_MS)),
        Err(why) if error::is_unsupported(&why) => Err(cannot()),
        Err(why) => Err(why.message().to_string()),
    }
}

/// An offer for each subtitle track of the item that can be read here.
///
/// # Errors
///
/// A loan that fails.
pub fn offers(
    content_type: &str,
    item: OutputItem,
    ask: OutputAsk,
    mut lent: Object<dyn Lent>,
) -> Result<Offers, ProviderError> {
    let mut answer = Offers::default();
    if !supported(&item, content_type) {
        return Ok(answer);
    }
    let mut found = subtitles(&item);
    if let Some(wanted) = &ask.key {
        found.retain(|subtitle| key(&item, subtitle) == *wanted);
    }
    if found.is_empty() {
        return Ok(answer);
    }
    let engines = match lent.engines() {
        Ok(engines) => engines,
        Err(why) if error::is_busy(&why) => {
            answer.why.push(
                "what this node converts is still being found out; ask again in a moment"
                    .to_string(),
            );
            return Ok(answer);
        }
        Err(why) => return Err(why),
    };
    let Some(reader) = Reader::among(&engines) else {
        answer
            .why
            .push("this node has no converter that reads subtitles".to_string());
        return Ok(answer);
    };
    found.retain(|subtitle| {
        let why = reader.refuses(subtitle);
        let read = why.is_none();
        answer.why.extend(why);
        read
    });
    let mut duration = length_ms(&item);
    if found
        .iter()
        .any(|subtitle| matches!(subtitle.place, Place::Inside { .. }))
    {
        match readable(&mut *lent) {
            Ok(said) => duration = duration.or(said),
            Err(why) => {
                answer.why.push(why);
                found.retain(|subtitle| matches!(subtitle.place, Place::Beside { .. }));
            }
        }
    }
    if found.is_empty() {
        return Ok(answer);
    }
    let Some(duration) = duration else {
        answer
            .why
            .push("its length is not known, so its subtitles are not given".to_string());
        return Ok(answer);
    };
    let played = ask
        .takes
        .iter()
        .any(|take| formats::matches(&take.format, FORMAT));
    answer.offers = found
        .iter()
        .map(|subtitle| offer(&item, subtitle, duration.div_ceil(UNIT_MS), played))
        .filter(|offer| is_key(&offer.key))
        .collect();
    Ok(answer)
}

/// The stretch a unit is for, and where its screens may lie.
#[derive(Debug, Clone, Copy)]
struct Span {
    from_ms: u64,
    to_ms: u64,
    /// Screens from here on belong to no unit before the next.
    past_ms: u64,
    film_ms: u64,
}

impl Span {
    fn of(unit: u64, film_ms: u64) -> Result<Span, ProviderError> {
        let units = film_ms.div_ceil(UNIT_MS);
        if unit >= units {
            return Err(error::not_found(&format!(
                "there is no unit {unit}: it has {units}"
            )));
        }
        let from_ms = unit * UNIT_MS;
        let to_ms = film_ms.min(from_ms + UNIT_MS);
        // The last takes what a film longer than it says still has to say.
        let past_ms = if unit + 1 == units {
            film_ms.saturating_add(SLACK_MS as u64 + 1)
        } else {
            to_ms
        };
        Ok(Span {
            from_ms,
            to_ms,
            past_ms,
            film_ms,
        })
    }
}

/// The screens of a span as they are read.
struct Gathered {
    span: Span,
    /// The last screen at or before the stretch begins, and its size.
    before: Option<(Shown, usize)>,
    within: Vec<Shown>,
    bytes: usize,
    passed: usize,
    /// A screen past the stretch has come: everything in it is known.
    done: bool,
}

impl Gathered {
    fn new(span: Span) -> Gathered {
        Gathered {
            span,
            before: None,
            within: Vec::new(),
            bytes: 0,
            passed: 0,
            done: false,
        }
    }

    /// Takes a screen at `at` of its track's clock, `length` long, of `size` bytes.
    fn take(
        &mut self,
        times: cibucan_media::TimeBase,
        (at, length): (i64, u64),
        mut screen: CueScreen,
        size: usize,
    ) -> Result<(), ProviderError> {
        let nonsense = || error::bad_value("the track says times that cannot be its film's");
        self.passed += 1;
        if self.passed > PASSED {
            return Err(error::bad_value("the track gives screens without end"));
        }
        let at_ms = times.millis(at).ok_or_else(nonsense)?;
        let film_ms = i64::try_from(self.span.film_ms).unwrap_or(i64::MAX);
        if at_ms < -SLACK_MS || at_ms > film_ms.saturating_add(SLACK_MS) {
            return Err(nonsense());
        }
        let held = [
            Some(length).filter(|length| *length > 0),
            screen.time_out.take(),
        ]
        .into_iter()
        .flatten()
        .min();
        let end_ms = held.map(|held| {
            let end = i64::try_from(held)
                .ok()
                .and_then(|held| times.millis(at.saturating_add(held)))
                .unwrap_or(i64::MAX);
            u64::try_from(end).unwrap_or(0).min(self.span.film_ms)
        });
        let at_ms = u64::try_from(at_ms).unwrap_or(0);
        if at_ms >= self.span.past_ms {
            self.done = true;
            return Ok(());
        }
        trim(&mut screen);
        let shown = Shown {
            at_ms,
            end_ms: end_ms.filter(|end| *end > at_ms),
            screen,
        };
        if at_ms <= self.span.from_ms {
            let old = self
                .before
                .replace((shown, size))
                .map_or(0, |(_, size)| size);
            self.bytes = self.bytes + size - old;
        } else {
            self.within.push(shown);
            self.bytes += size;
        }
        if self.bytes > UNIT_BYTES || self.within.len() > SCREENS {
            return Err(error::bad_value(
                "a stretch of this track holds more than is given at once",
            ));
        }
        Ok(())
    }

    fn stretch(self) -> Stretch {
        let from_ms = self.span.from_ms;
        let showing = self
            .before
            .map(|(shown, _)| shown)
            .filter(|shown| shown.end_ms.is_none_or(|end| end > from_ms));
        let mut screens: Vec<Shown> = showing.into_iter().chain(self.within).collect();
        screens.sort_by_key(|shown| shown.at_ms);
        // Before its first screen nothing shows, so one that clears says nothing there.
        let silent = screens
            .iter()
            .take_while(|shown| shown.screen.is_clear())
            .count();
        screens.drain(..silent);
        Stretch {
            from_ms,
            to_ms: self.span.to_ms,
            screens,
        }
    }
}

/// Holds a screen's text to its bounds.
fn trim(screen: &mut CueScreen) {
    screen.lines.truncate(LINES);
    for line in &mut screen.lines {
        line.spans.truncate(SPANS);
        for span in &mut line.spans {
            if let Some((end, _)) = span.text.char_indices().nth(LINE_CHARS) {
                span.text.truncate(end);
            }
        }
    }
}

/// What wakes a reading that waits for its engine.
#[derive(Default)]
struct Woken {
    woken: Mutex<bool>,
    changed: Condvar,
}

impl Woken {
    fn wake(&self) {
        *self.woken.lock().unwrap_or_else(PoisonError::into_inner) = true;
        self.changed.notify_all();
    }

    fn wait(&self, most: Duration) {
        let woken = self.woken.lock().unwrap_or_else(PoisonError::into_inner);
        let (mut woken, _) = self
            .changed
            .wait_timeout_while(woken, most, |woken| !*woken)
            .unwrap_or_else(PoisonError::into_inner);
        *woken = false;
    }
}

/// Reads track `counted` of the container `input` into the screens of `span`.
fn read(
    lent: &mut dyn Lent,
    reader: &Reader,
    subtitle: &Subtitle,
    counted: u32,
    input: &mut dyn Read,
    span: Span,
) -> Result<Stretch, ProviderError> {
    let woken = Arc::new(Woken::default());
    let wake = {
        let woken = Arc::clone(&woken);
        cibucan::flow::signal(move || woken.wake())
    };
    let mut options = Map::new();
    options.set("text_track", u64::from(counted));
    let open = Open {
        edges: vec!["split".to_string(), "cues".to_string()],
        inputs: vec![Described::new(BYTES)],
        options,
        ..Open::default()
    };
    // What the node or the engine refuses keeps its status: a node with no place for it says when to come again.
    let mut run = RunHandle::new(lent.run(&reader.engine, open, wake)?);
    let gathered = drive(
        &mut run,
        subtitle,
        input,
        Gathered::new(span),
        &woken,
        SILENT,
    );
    let _ = run.cancel();
    Ok(gathered?.stretch())
}

fn drive(
    run: &mut RunHandle,
    subtitle: &Subtitle,
    input: &mut dyn Read,
    mut gathered: Gathered,
    woken: &Woken,
    silent: Duration,
) -> Result<Gathered, ProviderError> {
    let failed = |why: ProviderError| match why.status {
        Status::GUATIAO_ERR_BUSY => why,
        _ => ProviderError::new(
            why.status,
            &format!("{} could not be read: {}", subtitle.called(), why.message()),
        ),
    };
    let mut into = Slots::new(SLOTS);
    let mut from = Slots::new(SLOTS);
    let began = Instant::now();
    let mut moved_at = began;
    let mut described = None;
    let (mut read_all, mut said_end) = (false, false);
    while !gathered.done {
        while !read_all && !into.is_full() {
            let mut bytes = vec![0; CHUNK];
            let got = input
                .read(&mut bytes)
                .map_err(|why| error::internal(&format!("its file could not be read: {why}")))?;
            if got == 0 {
                read_all = true;
                break;
            }
            bytes.truncate(got);
            let _ = into.put(cibucan::unit::unit_of_vec(bytes));
        }
        let mut moved = 0;
        if !into.is_empty() {
            moved += run.offer(0, &mut into).map_err(failed)?.count;
        } else if !said_end {
            run.end(0).map_err(failed)?;
            said_end = true;
            moved += 1;
        }
        let pulled = run.pull(0, &mut from).map_err(failed)?;
        moved += pulled.count;
        if pulled.changed {
            let said = CueDescription::of(&run.describe(0).map_err(failed)?)
                .ok_or_else(|| error::internal("the engine did not say what it reads"))?;
            // The catalog's tracks and the engine's may not count alike.
            let same = subtitle
                .codec
                .as_deref()
                .is_none_or(|codec| engine_names(codec).contains(&said.codec.as_str()));
            if !same && matches!(subtitle.place, Place::Inside { .. }) {
                return Err(error::internal(&format!(
                    "{} is not the track the engine found at its place",
                    subtitle.called()
                )));
            }
            described = Some(said.time_base);
        }
        while let Some(unit) = from.take() {
            let times = described
                .ok_or_else(|| error::internal("a screen before what it reads was said"))?;
            let bytes = unit.bytes(0).unwrap_or_default();
            let screen = CueScreen::of(&unit)
                .ok_or_else(|| error::internal("the engine gave what is no screen"))?;
            let size = bytes.len();
            gathered.take(times, (unit.start(), unit.length()), screen, size)?;
        }
        if pulled.ended {
            break;
        }
        if moved == 0 {
            if moved_at.elapsed() > silent {
                return Err(error::internal(&format!(
                    "{} could not be read: the engine stopped answering",
                    subtitle.called()
                )));
            }
            woken.wait(Duration::from_millis(100));
        } else {
            moved_at = Instant::now();
        }
        if began.elapsed() > DEADLINE {
            return Err(error::internal(&format!(
                "{} could not be read in {} s",
                subtitle.called(),
                DEADLINE.as_secs()
            )));
        }
    }
    Ok(gathered)
}

/// The bytes of a subtitle file beside the film, whole.
fn beside(lent: &mut dyn Lent, name: &str) -> Result<Vec<u8>, ProviderError> {
    let mut stream = lent.beside(name)?;
    let large = || {
        error::bad_value(&format!(
            "{}: a subtitle file may hold at most {} MiB",
            bounded(name),
            FILE_BYTES / 1024 / 1024
        ))
    };
    let mut bytes = Vec::new();
    areyto_kit::Reader::at(&mut *stream, 0)
        .take(FILE_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|why| error::internal(&format!("{} could not be read: {why}", bounded(name))))?;
    if bytes.len() as u64 > FILE_BYTES {
        return Err(large());
    }
    Ok(bytes)
}

/// The bytes of one unit of an offer: a [`Stretch`] in guatiao's wire encoding.
///
/// # Errors
///
/// Not found for a key that is no offer of this item or a unit it does not have; bad value for a track that says what
/// cannot be; the node's busy answer; and in words for a track or a file that could not be read.
pub fn open(
    content_type: &str,
    item: OutputItem,
    wanted: Wanted,
    mut lent: Object<dyn Lent>,
) -> Result<Object<dyn ByteStream>, ProviderError> {
    let none = || error::not_found("no such subtitles of this item");
    if !supported(&item, content_type) {
        return Err(none());
    }
    let subtitle = subtitles(&item)
        .into_iter()
        .find(|subtitle| key(&item, subtitle) == wanted.key)
        .ok_or_else(none)?;
    let unit = wanted
        .unit
        .ok_or_else(|| error::bad_value("subtitles are given by unit: say which"))?;
    let file = match &subtitle.place {
        Place::Beside { name } => Some(beside(&mut *lent, name)?),
        Place::Inside { .. } => None,
    };
    let duration = match length_ms(&item) {
        Some(duration) => duration,
        None => readable(&mut *lent)
            .map_err(|why| error::unsupported(&why))?
            .ok_or_else(|| error::unsupported("the film's length is not known"))?,
    };
    let span = Span::of(unit, duration)?;
    // A file beside the film can change while the film does not.
    let kept = match &file {
        Some(bytes) => format!("cues-1/{}/{unit}/{:x}", wanted.key, Sha256::digest(bytes)),
        None => format!("cues-1/{}/{unit}", wanted.key),
    };
    if let Some(bytes) = lent.recall(&kept)? {
        return Ok(Memory::new(bytes.as_ref().to_vec()).into_object());
    }
    let reader = Reader::among(&lent.engines()?)
        .ok_or_else(|| error::unsupported("this node has no converter that reads subtitles"))?;
    if let Some(why) = reader.refuses(&subtitle) {
        return Err(error::unsupported(&why));
    }
    let stretch = match (&subtitle.place, file) {
        (Place::Inside { counted, .. }, _) => {
            let at = span.from_ms.saturating_sub(LEAD_MS);
            // A file with no index is read as it is, and fails there in words of its own.
            let own = file::facts(&mut *lent).map_or(Own::Sliced, |facts| facts.own);
            let mut input = slice::between(
                Sliceable::of(File::open(&mut *lent)?, &own)?,
                at,
                span.to_ms.saturating_add(TAIL_MS),
            )
            .map_err(|why| {
                error::internal(&format!("its file could not be read from {at} ms: {why}"))
            })?;
            read(&mut *lent, &reader, &subtitle, *counted, &mut input, span)?
        }
        (Place::Beside { .. }, Some(file)) => read(
            &mut *lent,
            &reader,
            &subtitle,
            0,
            &mut file.as_slice(),
            span,
        )?,
        (Place::Beside { .. }, None) => return Err(none()),
    };
    let bytes = wire::to_bytes_of(&stretch)
        .map_err(|why| error::internal(&format!("the stretch could not be written: {why}")))?;
    if bytes.len() > UNIT_BYTES {
        return Err(error::bad_value(
            "a stretch of this track holds more than is given at once",
        ));
    }
    // A node may decline to keep a large one.
    let _ = lent.remember(&kept, &bytes);
    Ok(Memory::new(bytes).into_object())
}

#[cfg(all(test, feature = "testing"))]
mod tests {
    use areyto_api::cibucan::Step as _;
    use cibucan_media::TimeBase;
    use cibucan_media::cues::{CueLine, CueSpan};

    use super::*;
    use crate::testing::{Cued, Fault};

    const MILLIS: TimeBase = TimeBase::of(1, 1_000);

    fn words(text: &str) -> CueScreen {
        CueScreen {
            lines: vec![CueLine {
                spans: vec![CueSpan {
                    text: text.to_string(),
                    italic: false,
                }],
            }],
            ..CueScreen::default()
        }
    }

    #[test]
    fn a_screen_at_a_border_is_the_next_units_and_one_ended_by_it_is_not() {
        let span = Span::of(1, 90_000).expect("a span");
        let mut gathered = Gathered::new(span);
        for (at, length, text) in [
            (20_000, 10_000, "ended as it begins"),
            (30_000, 1_000, "its first"),
            (60_000, 1_000, "the next unit's"),
        ] {
            gathered
                .take(MILLIS, (at, length), words(text), 10)
                .expect("taken");
        }
        assert!(gathered.done);
        let screens = gathered.stretch().screens;
        assert_eq!(screens.len(), 1);
        assert_eq!(
            (screens[0].at_ms, screens[0].end_ms),
            (30_000, Some(31_000))
        );
    }

    #[test]
    fn a_screen_without_an_end_keeps_its_time_out_as_one_and_text_is_bounded() {
        let mut gathered = Gathered::new(Span::of(0, 45_000).expect("a span"));
        let mut screen = words(&"x".repeat(LINE_CHARS + 5));
        screen.time_out = Some(7_000);
        gathered
            .take(MILLIS, (1_000, 0), screen, 10)
            .expect("taken");
        let shown = gathered.stretch().screens.remove(0);
        assert_eq!(shown.end_ms, Some(8_000));
        assert_eq!(shown.screen.time_out, None);
        assert_eq!(shown.screen.text().len(), LINE_CHARS);
    }

    #[test]
    fn a_stretch_holds_so_many_bytes_and_no_more() {
        let mut gathered = Gathered::new(Span::of(0, 60_000).expect("a span"));
        // What is replaced before the stretch begins is not held.
        for _ in 0..3 {
            gathered
                .take(MILLIS, (0, 0), words("a"), UNIT_BYTES)
                .expect("one screen showing");
        }
        let why = gathered
            .take(MILLIS, (1_000, 0), words("b"), 1)
            .expect_err("too much");
        assert!(
            why.message().contains("more than is given at once"),
            "{why}"
        );
    }

    #[test]
    fn an_engine_that_stops_answering_is_given_up() {
        let woken = Woken::default();
        let mut options = Map::new();
        options.set("text_track", 0u64);
        let open = Open {
            options,
            ..Open::default()
        };
        let run = Cued(Fault::Silent)
            .open(open, cibucan::flow::signal(|| {}))
            .expect("a run");
        let subtitle = Subtitle {
            place: Place::Inside {
                track: 0,
                counted: 0,
            },
            codec: None,
            language: None,
            name: None,
            forced: false,
            hearing_impaired: false,
            default: false,
        };
        let why = drive(
            &mut RunHandle::new(run),
            &subtitle,
            &mut std::io::empty(),
            Gathered::new(Span::of(0, 30_000).expect("a span")),
            &woken,
            Duration::from_millis(50),
        )
        .map(drop)
        .expect_err("given up");
        assert!(why.message().contains("stopped answering"), "{why}");
    }
}
