//! Cue sheets: the tracks of one audio file, read from a sheet beside it or embedded in it, as
//! parts of the file.
//!
//! A sheet is a line format (the CDRWIN cue sheet): `TITLE`, `PERFORMER` and `FILE` at the top,
//! then `TRACK nn AUDIO` with its own `TITLE`, `PERFORMER` and `INDEX 01 mm:ss:ff`, where a
//! frame is 1/75 of a second. Other commands are skipped. A sheet is untrusted input: nothing
//! here panics on it, and a sheet larger than [`MAX_SIZE`] is refused by its reader.

use areyto_api::facets::{FacetValue, Part, Selector, id};
use areyto_api::guatiao::Value;
use areyto_api::guatiao::library::ProviderError;
use areyto_api::shape::Position;
use areyto_api::{error, names};

/// The largest sheet read, in bytes.
pub const MAX_SIZE: u64 = 1024 * 1024;

/// One track of a sheet.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Track {
    /// Its number, as the sheet writes it.
    pub number: u32,
    /// Its title, when the sheet gives one.
    pub title: Option<String>,
    /// Its performer, when the sheet gives one.
    pub performer: Option<String>,
    /// Where it starts in its file (`INDEX 01`), in milliseconds.
    pub start_ms: u64,
}

/// One `FILE` of a sheet and its tracks, in order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct File {
    /// The file's name as the sheet writes it.
    pub name: String,
    /// Its tracks.
    pub tracks: Vec<Track>,
}

/// A cue sheet.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Sheet {
    /// The album's title.
    pub title: Option<String>,
    /// The album's performer.
    pub performer: Option<String>,
    /// Its files, in order; a sheet embedded in a file may name none, and its tracks are then
    /// one file's with an empty name.
    pub files: Vec<File>,
}

/// `mm:ss:ff` as milliseconds, rounded down.
fn timestamp(text: &str) -> Option<u64> {
    let mut parts = text.split(':');
    let (m, s, f) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() {
        return None;
    }
    let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
    if !(digits(m) && digits(s) && digits(f)) {
        return None;
    }
    let (m, s, f): (u64, u64, u64) = (m.parse().ok()?, s.parse().ok()?, f.parse().ok()?);
    if s >= 60 || f >= 75 {
        return None;
    }
    m.checked_mul(60_000)?
        .checked_add(s * 1000)?
        .checked_add(f * 1000 / 75)
}

/// The text of a quoted or bare argument, and what follows it.
fn argument(rest: &str) -> (String, &str) {
    let rest = rest.trim_start();
    match rest.strip_prefix('"') {
        Some(inner) => match inner.find('"') {
            Some(end) => (inner[..end].to_string(), &inner[end + 1..]),
            None => (inner.trim_end().to_string(), ""),
        },
        None => {
            let end = rest.find(char::is_whitespace).unwrap_or(rest.len());
            (rest[..end].to_string(), &rest[end..])
        }
    }
}

/// Reads a sheet.
///
/// # Errors
///
/// `bad_value` naming the line for a `TRACK` without a number, an `INDEX` that is not
/// `mm:ss:ff`, a track with no `INDEX 01`, or a sheet with no track.
pub fn parse(text: &str) -> Result<Sheet, ProviderError> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let mut sheet = Sheet::default();
    let mut track: Option<(Track, bool)> = None;
    let bad = |line: usize, what: &str| error::bad_value(&format!("cue sheet line {line}: {what}"));
    let close = |sheet: &mut Sheet, track: Option<(Track, bool)>, line: usize| {
        let Some((track, indexed)) = track else {
            return Ok(());
        };
        if !indexed {
            return Err(bad(
                line,
                &format!("track {} has no INDEX 01", track.number),
            ));
        }
        if sheet.files.is_empty() {
            sheet.files.push(File::default());
        }
        if let Some(file) = sheet.files.last_mut() {
            file.tracks.push(track);
        }
        Ok(())
    };
    for (n, raw) in text.lines().enumerate() {
        let line = n + 1;
        let trimmed = raw.trim();
        let (command, rest) = trimmed
            .split_once(char::is_whitespace)
            .unwrap_or((trimmed, ""));
        match command.to_ascii_uppercase().as_str() {
            "FILE" => {
                close(&mut sheet, track.take(), line)?;
                sheet.files.push(File {
                    name: argument(rest).0,
                    tracks: Vec::new(),
                });
            }
            "TRACK" => {
                close(&mut sheet, track.take(), line)?;
                let (number, _) = argument(rest);
                let number = number
                    .parse()
                    .map_err(|_| bad(line, &format!("'{number}' is not a track number")))?;
                track = Some((
                    Track {
                        number,
                        ..Track::default()
                    },
                    false,
                ));
            }
            "TITLE" | "PERFORMER" => {
                let value = Some(argument(rest).0).filter(|v| !v.is_empty());
                let title = command.eq_ignore_ascii_case("TITLE");
                match (&mut track, title) {
                    (Some((t, _)), true) => t.title = value,
                    (Some((t, _)), false) => t.performer = value,
                    (None, true) => sheet.title = value,
                    (None, false) => sheet.performer = value,
                }
            }
            "INDEX" => {
                let (number, after) = argument(rest);
                let (at, _) = argument(after);
                let ms =
                    timestamp(&at).ok_or_else(|| bad(line, &format!("'{at}' is not mm:ss:ff")))?;
                match (&mut track, number.parse::<u32>()) {
                    (Some((t, indexed)), Ok(1)) => {
                        t.start_ms = ms;
                        *indexed = true;
                    }
                    (Some(_), Ok(_)) => {}
                    (Some(_), Err(_)) => {
                        return Err(bad(line, &format!("'{number}' is not an index number")));
                    }
                    (None, _) => return Err(bad(line, "an INDEX before any TRACK")),
                }
            }
            _ => {}
        }
    }
    close(&mut sheet, track.take(), text.lines().count())?;
    if sheet.files.iter().all(|f| f.tracks.is_empty()) {
        return Err(error::bad_value("a cue sheet with no track"));
    }
    Ok(sheet)
}

/// The tracks of the sheet's file named `name` (compared without case or folder), or of its only
/// file; none when the sheet names several files and none is `name`.
pub fn tracks_of<'a>(sheet: &'a Sheet, name: &str) -> &'a [Track] {
    let base = |n: &str| n.rsplit(['/', '\\']).next().unwrap_or(n).to_lowercase();
    let wanted = base(name);
    match sheet.files.as_slice() {
        [only] => &only.tracks,
        files => files
            .iter()
            .find(|f| base(&f.name) == wanted)
            .map_or(&[], |f| f.tracks.as_slice()),
    }
}

/// Each of `tracks` as a part of item kind `item_kind`: keyed by its number, a `time` selector to
/// the next track's start (the last to the end), positioned on the `track` axis, its title and
/// performer as `title` and `people` values written by `source`.
pub fn parts(tracks: &[Track], item_kind: &str, source: &str) -> Vec<Part> {
    let text = |facet: &str, value: &str| FacetValue {
        facet: facet.to_string(),
        value: Value::from(value),
        source: source.to_string(),
        ..FacetValue::default()
    };
    tracks
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let end = tracks.get(i + 1).map(|next| next.start_ms);
            let mut facets = Vec::new();
            facets.extend(t.title.as_deref().map(|v| text(id::TITLE, v)));
            facets.extend(t.performer.as_deref().map(|v| text(id::PEOPLE, v)));
            Part {
                key: t.number.to_string(),
                title: t
                    .title
                    .clone()
                    .unwrap_or_else(|| format!("Track {}", t.number)),
                item_kind: item_kind.to_string(),
                selector: Selector::time(t.start_ms, end.filter(|e| *e > t.start_ms)),
                positions: vec![Position {
                    axis: names::axis::TRACK.to_string(),
                    index: t.number.to_string(),
                    ..Position::default()
                }],
                facets,
                times: Vec::new(),
            }
        })
        .collect()
}
