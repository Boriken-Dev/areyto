//! What a video's path says it is: hunch reads the release name, and a few rules guard what it
//! gets wrong (a year inside a title read as season and episode, a date read as an episode).

use crate::kind;

/// Subtitle files that belong to the video they are named after.
pub const SUBTITLE_EXTENSIONS: &[&str] = &["srt", "ass", "ssa", "vtt", "sub", "idx", "sup"];

/// Words that number the discs of one video split in files: `-cd1`, `.part2`, ` disc1`.
const DISC_WORDS: &[&str] = &["cd", "dvd", "disc", "disk", "part", "pt"];

/// Folders beside a film's or a series' files that hold what came with it, never a film or an episode of their own.
const EXTRAS_FOLDERS: &[&str] = &[
    "extra",
    "extras",
    "featurette",
    "featurettes",
    "behind the scenes",
    "deleted scenes",
    "special features",
    "interviews",
    "trailer",
    "trailers",
    "bonus",
    "samples",
];

/// What a file's name ends in, after a hyphen, when it came with the film or the episode of the name before it, as Kodi,
/// Jellyfin and Plex name one: `Film (2010)-trailer.mov`.
const EXTRAS_ENDINGS: &[&str] = &[
    "trailer",
    "sample",
    "featurette",
    "behindthescenes",
    "deleted",
    "deletedscene",
    "interview",
    "scene",
    "short",
];

/// Whether a file's name says that it came with something else: by its ending, or, in a folder, `trailer` alone.
fn ends_as_extra(path: &str, stem: &str) -> bool {
    match stem.rsplit_once('-') {
        Some((before, word)) => {
            !before.trim().is_empty() && EXTRAS_ENDINGS.iter().any(|e| word.eq_ignore_ascii_case(e))
        }
        None => path.contains('/') && stem.eq_ignore_ascii_case("trailer"),
    }
}

/// The folder a series' season 0 is often kept in, beside clips that are no episode.
const SPECIALS_FOLDERS: &[&str] = &["specials"];

/// Whether a path is inside a folder of something called one of `names`: `Film (2010)/Extras/Interview.mkv`, but not
/// `Extras/Film.mkv`, a library's own folder.
fn inside(path: &str, names: &[&str]) -> bool {
    let mut folders = path.split('/').rev().skip(1).peekable();
    while let Some(folder) = folders.next() {
        let named = names.iter().any(|e| folder.trim().eq_ignore_ascii_case(e));
        if named && folders.peek().is_some() {
            return true;
        }
    }
    false
}

/// What a video's path says.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Name {
    /// `movie`, `episode` or `video`.
    pub kind: &'static str,
    /// The movie's or the series' title.
    pub title: Option<String>,
    /// The release year.
    pub year: Option<i32>,
    /// The season, for an episode numbered within one.
    pub season: Option<u32>,
    /// The episode numbers: one, or several for a file holding a run of them.
    pub episodes: Vec<u32>,
    /// The episode's own title.
    pub episode_title: Option<String>,
    /// A date in the name, `YYYY-MM-DD`.
    pub date: Option<String>,
    /// Which disc of several this file is.
    pub disc: Option<u32>,
}

fn stem(file: &str) -> (&str, &str) {
    file.rsplit_once('.').unwrap_or((file, ""))
}

/// The file name's last component, without its folders.
pub fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// `Title (2010)`, the way media servers name a movie: the title and the year.
fn title_and_year(stem: &str) -> Option<(String, i32)> {
    let (title, rest) = stem.trim_end().rsplit_once(" (")?;
    let year = rest.strip_suffix(')')?;
    if year.len() != 4 || !year.bytes().all(|b| b.is_ascii_digit()) || title.trim().is_empty() {
        return None;
    }
    Some((title.trim().to_string(), year.parse().ok()?))
}

/// A stem without the tags in square brackets that end it: `Film (2010) [EXTENDED] [1080p,5.1]` is `Film (2010)`.
/// Left whole when what is before them ends in a number after a dash (`Show - 12 (2010) [1080p]`), an episode's.
fn untagged(stem: &str) -> &str {
    let mut bare = stem.trim_end();
    while let Some(open) = bare.strip_suffix(']').and_then(|b| b.rfind('[')) {
        bare = bare[..open].trim_end();
    }
    let numbered = title_and_year(bare).is_some_and(|(title, _)| {
        title
            .rsplit_once(" - ")
            .is_some_and(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
    });
    if numbered { stem } else { bare }
}

/// Whether a stem numbers an episode explicitly: `S01E02` or `1x02`.
fn marks_episode(stem: &str) -> bool {
    let b = stem.as_bytes();
    let digits = |from: usize| b[from..].iter().take_while(|c| c.is_ascii_digit()).count();
    (0..b.len()).any(|i| {
        let boundary = i == 0 || !b[i - 1].is_ascii_alphanumeric();
        if !boundary {
            return false;
        }
        if b[i].eq_ignore_ascii_case(&b's') {
            let s = digits(i + 1);
            (1..=3).contains(&s)
                && b.get(i + 1 + s)
                    .is_some_and(|c| c.eq_ignore_ascii_case(&b'e'))
                && digits(i + 2 + s) >= 1
        } else {
            let s = digits(i);
            (1..=2).contains(&s)
                && b.get(i + s).is_some_and(|c| c.eq_ignore_ascii_case(&b'x'))
                && (2..=3).contains(&digits(i + s + 1))
        }
    })
}

/// A stem ending in a disc number (`Film (2010)-cd2`): the name before it (`Film (2010)`), the
/// name up to the number (`Film (2010)-cd`) and the number.
fn disc(stem: &str) -> Option<(&str, &str, u32)> {
    let lower = stem.to_ascii_lowercase();
    let digits = lower.bytes().rev().take_while(u8::is_ascii_digit).count();
    if digits == 0 || digits > 2 {
        return None;
    }
    let head = &lower[..lower.len() - digits];
    let word = DISC_WORDS.iter().find(|w| head.ends_with(*w))?;
    let before = head.len() - word.len();
    if !lower[..before].ends_with(['-', '_', '.', ' ']) {
        return None;
    }
    let base = stem[..before].trim_end_matches(['-', '_', '.', ' ']);
    Some((base, &stem[..head.len()], stem[head.len()..].parse().ok()?))
}

fn positive(n: i32) -> Option<u32> {
    u32::try_from(n).ok()
}

/// What a video's path (`Show/Season 1/Show S01E02.mkv`) says it is.
pub fn parse(path: &str) -> Name {
    let file = file_name(path);
    let (stem, _) = stem(file);
    let split = disc(stem);
    let bare = split.map_or(stem, |(base, _, _)| base);
    // Its name is its title: a number in it (`Interview 2`) is no episode, and the film's year is not its own.
    let by_its_name = || Name {
        kind: kind::VIDEO,
        title: Some(bare.trim().to_string()).filter(|t| !t.is_empty()),
        disc: split.map(|(_, _, n)| n),
        ..Name::default()
    };
    if ends_as_extra(path, stem) || inside(path, EXTRAS_FOLDERS) && !marks_episode(stem) {
        return by_its_name();
    }
    let found = hunch::hunch(path);
    let mut name = Name {
        kind: kind::VIDEO,
        title: found.title().map(str::to_string),
        year: found.year(),
        date: found.date().map(str::to_string),
        disc: split.map(|(_, _, n)| n),
        ..Name::default()
    };
    // A movie named the way media servers name one, whatever the title holds: `2049` is no episode.
    if !marks_episode(stem)
        && let Some((title, year)) = title_and_year(untagged(bare))
    {
        name.kind = kind::MOVIE;
        name.title = Some(title);
        name.year = Some(year);
        name.date = None;
        return name;
    }
    if found.is_episode() {
        let season = found.season().and_then(positive);
        let mut episodes: Vec<u32> = found
            .all(hunch::Property::Episode)
            .into_iter()
            .filter_map(|e| e.parse().ok())
            .collect();
        // A date's day is not an episode number.
        if name.date.is_some() && season.is_none() {
            episodes.clear();
        }
        if !episodes.is_empty() {
            name.kind = kind::EPISODE;
            name.season = season;
            name.episodes = episodes;
            name.episode_title = found.episode_title().map(str::to_string);
            return name;
        }
    }
    if inside(path, SPECIALS_FOLDERS) {
        return by_its_name();
    }
    if found.is_episode() {
        return name;
    }
    if found.is_movie()
        && name.title.is_some()
        && (name.year.is_some() || found.confidence() != hunch::Confidence::Low)
    {
        name.kind = kind::MOVIE;
    }
    name
}

/// The siblings that belong to a video: its subtitles (`<stem>.srt`, `<stem>.en.forced.srt`) and,
/// for the first of several discs, the other discs.
pub fn parts(file: &str, siblings: &[String]) -> Vec<String> {
    let (stem, ext) = stem(file);
    let first_disc = disc(stem)
        .filter(|(_, _, n)| *n == 1)
        .map(|(_, head, _)| head);
    siblings
        .iter()
        .filter(|s| s.as_str() != file)
        .filter(|s| {
            let (s_stem, s_ext) = self::stem(s);
            let s_ext = s_ext.to_ascii_lowercase();
            if SUBTITLE_EXTENSIONS.contains(&s_ext.as_str()) {
                return s_stem == stem
                    || s_stem
                        .strip_prefix(stem)
                        .is_some_and(|rest| rest.starts_with('.'));
            }
            match (first_disc, disc(s_stem)) {
                (Some(head), Some((_, s_head, n))) => {
                    n > 1 && s_head.eq_ignore_ascii_case(head) && s_ext.eq_ignore_ascii_case(ext)
                }
                _ => false,
            }
        })
        .cloned()
        .collect()
}
