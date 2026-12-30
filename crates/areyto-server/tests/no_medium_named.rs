//! Only providers know a medium: no crate under `crates/` but `areyto-kit` (which providers share), and nothing of
//! the app outside `lib/players/`, names a format, a codec, a medium or a measure only some media have, and no such
//! crate depends on a library that does.
//!
//! Each part that still does is held at a count in [`HELD`], which only goes down: more fails, and so does fewer
//! until the count is lowered. A part that is not listed is held at none, so a new crate names nothing.
//!
//! Comments are not read; names and strings are. A crate's tests may name what they test with. The standard library
//! is all this needs.

extern crate alloc;

use alloc::collections::BTreeMap;
use core::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};

/// A part still naming media: its folder, how many names its sources hold, and how many refused libraries its
/// manifest asks for.
struct Held {
    part: &'static str,
    names: usize,
    dependencies: usize,
}

/// What is left to move into providers. Lower a count as its names go; drop the line at zero.
const HELD: &[Held] = &[
    Held {
        part: "clients/app",
        names: 290,
        dependencies: 0,
    },
    Held {
        part: "crates/areyto-api",
        names: 261,
        dependencies: 0,
    },
    Held {
        part: "crates/areyto-core",
        names: 22,
        dependencies: 0,
    },
    Held {
        part: "crates/areyto-server",
        names: 137,
        dependencies: 1,
    },
];

/// Words that mean a medium, a format, a codec or a measure only some media have. A name matches when one to three
/// of its words joined are one of these, so `frame_rate`, `frameRate` and `FrameRate` are all `framerate`.
///
/// Words with an everyday meaning are left out, whatever they also mean for a medium: width, height, pixels, page,
/// track, lines, channels, frame, segment, playlist, chapter, image, picture, resolution, camera, duration.
const TERMS: &[&str] = &[
    // Media.
    "album",
    "albums",
    "audio",
    "audiobook",
    "book",
    "books",
    "comic",
    "comics",
    "episode",
    "episodes",
    "film",
    "films",
    "game",
    "games",
    "manga",
    "movie",
    "movies",
    "music",
    "packet",
    "packets",
    "photo",
    "photos",
    "podcast",
    "season",
    "seasons",
    "series",
    "song",
    "songs",
    "sound",
    "sounds",
    "subtitle",
    "subtitles",
    "tv",
    "video",
    "videos",
    // Containers, codecs and file formats.
    "aac",
    "ac3",
    "alac",
    "ass",
    "av01",
    "av1",
    "avc",
    "avc1",
    "avc3",
    "avi",
    "avif",
    "bmp",
    "cb7",
    "cbr",
    "cbz",
    "comicbook",
    "dts",
    "eac3",
    "epub",
    "extinf",
    "extm3u",
    "flac",
    "gif",
    "h264",
    "h265",
    "heic",
    "heif",
    "hev1",
    "hevc",
    "hls",
    "hvc1",
    "jpeg",
    "jpg",
    "m3u",
    "m3u8",
    "m4a",
    "m4b",
    "m4v",
    "matroska",
    "mjpeg",
    "mkv",
    "mobi",
    "mov",
    "mp2",
    "mp2t",
    "mp3",
    "mp4",
    "mp4a",
    "mpd",
    "mpeg",
    "mpeg1",
    "mpeg2",
    "mpeg4",
    "mpegts",
    "mpegurl",
    "msmpeg4v3",
    "ogg",
    "opus",
    "pcap",
    "pcapng",
    "pcm",
    "pdf",
    "pgs",
    "png",
    "quicktime",
    "srt",
    "ssa",
    "subrip",
    "tcpdump",
    "tiff",
    "truehd",
    "vc1",
    "vob",
    "vobsub",
    "vorbis",
    "vp09",
    "vp8",
    "vp9",
    "vtt",
    "wav",
    "webm",
    "webp",
    "webvtt",
    "wmv",
    "wmv3",
    "xhtml",
    // Where a medium's facts come from.
    "exif",
    "id3",
    "imdb",
    "nfo",
    "tmdb",
    "tvdb",
    // Measures and treatments only some media have.
    "aperture",
    "bitdepth",
    "bitrate",
    "channelcount",
    "codec",
    "codecs",
    "deinterlace",
    "deinterlaced",
    "dolby",
    "focal",
    "fps",
    "framecount",
    "frameinfo",
    "framelist",
    "framerate",
    "frames",
    "framespec",
    "hdr",
    "hertz",
    "interlaced",
    "isbn",
    "kbps",
    "khz",
    "kilobits",
    "maxchannels",
    "remux",
    "samplerate",
    "shutter",
    "stereo",
    "transcode",
    "transcoding",
];

/// Names that are a medium's in Rust, where no widget has them.
const RUST_TERMS: &[&str] = &["maxheight"];

/// Measures whose word is everyday elsewhere (a database's channels): a string that is nothing else is a measure's
/// key.
const KEYS: &[&str] = &["channels"];

/// The MIME types that name no medium: any bytes, the API's own formats, HTTP's, the files the web app is made of,
/// and the made-up ones of the test doubles. Every other type under one of [`MAJOR_TYPES`] is a medium's.
const NEUTRAL_TYPES: &[&str] = &[
    "application/*",
    "application/javascript",
    "application/json",
    "application/octet-stream",
    "application/vnd.guatiao.wire",
    "application/wasm",
    "application/x-ndjson",
    "application/x-www-form-urlencoded",
    "application/x-yaml",
    "application/yaml",
    "image/svg+xml",
    "text/*",
    "text/css",
    "text/csv",
    "text/event-stream",
    "text/html",
    "text/javascript",
    "text/plain",
    "text/x-mock",
    "text/x-mock-tile",
    "text/x-mock-upper",
    "text/yaml",
];

/// The first halves of MIME types.
const MAJOR_TYPES: &[&str] = &[
    "application",
    "audio",
    "font",
    "image",
    "message",
    "model",
    "multipart",
    "text",
    "video",
];

/// Libraries that know a medium, besides every library under `providers/`. A name ending in `*` stands for every
/// library starting so. `cibucan`, whose planner names no medium, is not one.
const REFUSED: &[&str] = &[
    "areyto-kit",
    "cibucan-*",
    "etherparse",
    "ffmpeg*",
    "gif",
    "hunch",
    "id3",
    "image",
    "imagesize",
    "jpeg-decoder",
    "kamadak-exif",
    "lofty",
    "lopdf",
    "matroska",
    "matroska-demuxer",
    "metaflac",
    "mp4",
    "mp4-atom",
    "mp4parse",
    "opus",
    "pcap",
    "pcap-parser",
    "pdf",
    "pdfium-render",
    "pktbaffle",
    "png",
    "pnet*",
    "resvg",
    "rsmpeg",
    "simple-dns",
    "symphonia*",
    "tls-parser",
    "webp",
    "zune-*",
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lang {
    Rust,
    Dart,
}

/// A source as the guard reads it: its comments blanked, and where its string literals' contents lie.
struct Code {
    text: Vec<u8>,
    strings: Vec<(usize, usize)>,
}

/// Blanks `text[from..to]`, keeping line ends so a hit's line stays right.
fn blank(text: &mut [u8], from: usize, to: usize) {
    for byte in &mut text[from..to] {
        if *byte != b'\n' {
            *byte = b' ';
        }
    }
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_'
}

/// The end of the block comment opening at `at`; both languages nest them.
fn block_comment(text: &[u8], at: usize) -> usize {
    let mut depth = 0;
    let mut i = at;
    while i < text.len() {
        if text[i..].starts_with(b"/*") {
            depth += 1;
            i += 2;
        } else if text[i..].starts_with(b"*/") {
            depth -= 1;
            i += 2;
            if depth == 0 {
                return i;
            }
        } else {
            i += 1;
        }
    }
    text.len()
}

/// A literal to read: how it closes and what a backslash and `${` mean in it.
#[derive(Clone, Copy)]
struct Quoting {
    quote: u8,
    /// How many quotes open and close it.
    count: usize,
    /// How many `#` follow the closing quotes.
    hashes: usize,
    /// No escapes and no interpolation.
    raw: bool,
    lang: Lang,
}

/// Where the literal whose quotes open at `at` ends: the end of its contents, then of its closing. An escape is
/// blanked: it is no part of a word.
fn literal(text: &mut [u8], at: usize, how: Quoting) -> (usize, usize) {
    let Quoting {
        quote,
        count,
        hashes,
        raw,
        lang,
    } = how;
    let mut i = at + count;
    while i < text.len() {
        if !raw && text[i] == b'\\' {
            let to = (i + 2).min(text.len());
            blank(text, i, to);
            i = to;
            continue;
        }
        if !raw && lang == Lang::Dart && text[i..].starts_with(b"${") {
            i = interpolation(text, i + 2);
            continue;
        }
        let closes = i + count + hashes <= text.len()
            && text[i..i + count].iter().all(|&b| b == quote)
            && text[i + count..i + count + hashes]
                .iter()
                .all(|&b| b == b'#');
        if closes {
            return (i, i + count + hashes);
        }
        i += 1;
    }
    (text.len(), text.len())
}

/// The end of the Dart interpolation whose code starts at `at`, past its closing brace; its own strings may hold
/// quotes and braces.
fn interpolation(text: &mut [u8], at: usize) -> usize {
    let mut depth = 1;
    let mut i = at;
    while i < text.len() {
        match text[i] {
            b'{' => depth += 1,
            b'}' => {
                depth -= 1;
                if depth == 0 {
                    return i + 1;
                }
            }
            quote @ (b'\'' | b'"') => {
                let how = dart_quoting(text, i, quote);
                i = literal(text, i, how).1;
                continue;
            }
            _ => {}
        }
        i += 1;
    }
    text.len()
}

fn dart_quoting(text: &[u8], at: usize, quote: u8) -> Quoting {
    let count = if text[at..].starts_with(&[quote; 3]) {
        3
    } else {
        1
    };
    let raw = at > 0 && text[at - 1] == b'r' && (at < 2 || !is_word(text[at - 2]));
    Quoting {
        quote,
        count,
        hashes: 0,
        raw,
        lang: Lang::Dart,
    }
}

fn read_code(source: &str, lang: Lang) -> Code {
    let mut text = source.as_bytes().to_vec();
    let mut strings = Vec::new();
    let rust = |quote, hashes, raw| Quoting {
        quote,
        count: 1,
        hashes,
        raw,
        lang: Lang::Rust,
    };
    let mut i = 0;
    while i < text.len() {
        let byte = text[i];
        if text[i..].starts_with(b"//") {
            let end = text[i..]
                .iter()
                .position(|&b| b == b'\n')
                .map_or(text.len(), |n| i + n);
            blank(&mut text, i, end);
            i = end;
        } else if text[i..].starts_with(b"/*") {
            let end = block_comment(&text, i);
            blank(&mut text, i, end);
            i = end;
        } else if byte == b'"' || (lang == Lang::Dart && byte == b'\'') {
            let how = match lang {
                Lang::Dart => dart_quoting(&text, i, byte),
                Lang::Rust => rust(byte, 0, false),
            };
            let (inside, end) = literal(&mut text, i, how);
            strings.push((i + how.count, inside));
            i = end;
        } else if lang == Lang::Rust && byte == b'r' && raw_opens(&text, i) {
            let hashes = text[i + 1..].iter().take_while(|&&b| b == b'#').count();
            let open = i + 1 + hashes;
            let (inside, end) = literal(&mut text, open, rust(b'"', hashes, true));
            strings.push((open + 1, inside));
            i = end;
        } else if lang == Lang::Rust && byte == b'\'' {
            // A character, or else a lifetime, which is left as it is.
            let escaped = text.get(i + 1) == Some(&b'\\');
            let width = source
                .get(i + 1..)
                .and_then(|rest| rest.chars().next())
                .map_or(1, char::len_utf8);
            if escaped || text.get(i + 1 + width) == Some(&b'\'') {
                let (_, end) = literal(&mut text, i, rust(b'\'', 0, false));
                blank(&mut text, i, end);
                i = end;
            } else {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    Code { text, strings }
}

/// Whether the `r` at `at` opens a raw string (`r"`, `r#"`, `br"`, `cr"`), not a name or a raw name (`r#type`).
fn raw_opens(text: &[u8], at: usize) -> bool {
    let before = |n: usize| at.checked_sub(n).map(|i| text[i]);
    let alone = match before(1) {
        Some(b'b' | b'c') => !before(2).is_some_and(is_word),
        other => !other.is_some_and(is_word),
    };
    let rest = &text[at + 1..];
    let hashes = rest.iter().take_while(|&&b| b == b'#').count();
    alone && rest.get(hashes) == Some(&b'"')
}

/// A medium's name found in a source.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Hit {
    line: usize,
    what: String,
}

/// The words of a name, each with where it starts: split at `_`, `-` and where the case turns (`frameRate`,
/// `HTTPServer`).
fn words(name: &[u8]) -> Vec<(usize, String)> {
    let mut words: Vec<(usize, String)> = Vec::new();
    let mut start = None;
    for i in 0..=name.len() {
        let byte = name.get(i).copied();
        let letter = byte.is_some_and(|b| b.is_ascii_alphanumeric());
        let turns = start.is_some_and(|from| {
            let upper = byte.is_some_and(|b| b.is_ascii_uppercase());
            let after_low = i > from && !name[i - 1].is_ascii_uppercase();
            let ends_capitals = i > from && name.get(i + 1).is_some_and(u8::is_ascii_lowercase);
            upper && (after_low || ends_capitals)
        });
        if let Some(from) = start
            && (!letter || turns)
        {
            let word = String::from_utf8_lossy(&name[from..i]).to_ascii_lowercase();
            words.push((from, word));
            start = None;
        }
        if letter && start.is_none() {
            start = Some(i);
        }
    }
    words
}

fn line_of(text: &[u8], at: usize) -> usize {
    1 + text[..at].iter().filter(|&&b| b == b'\n').count()
}

/// The MIME types in a literal: where each starts and ends, and whether it is neutral.
fn types_in(literal: &[u8]) -> Vec<(usize, usize, bool)> {
    let part = |b: u8| b.is_ascii_alphanumeric() || b".+*_-".contains(&b);
    let mut found = Vec::new();
    for (slash, _) in literal.iter().enumerate().filter(|(_, b)| **b == b'/') {
        let from = literal[..slash]
            .iter()
            .rposition(|&b| !part(b))
            .map_or(0, |at| at + 1);
        let to = slash
            + 1
            + literal[slash + 1..]
                .iter()
                .take_while(|&&b| part(b))
                .count();
        let whole = String::from_utf8_lossy(&literal[from..to]).to_ascii_lowercase();
        let Some((major, _)) = whole.split_once('/') else {
            continue;
        };
        // More of a path (`/text/x`, `text/x/y`) is no type.
        let path = literal.get(to) == Some(&b'/') || (from > 0 && literal[from - 1] == b'/');
        if !MAJOR_TYPES.contains(&major) || path {
            continue;
        }
        let neutral = NEUTRAL_TYPES.contains(&whole.trim_end_matches('.'));
        found.push((from, to, neutral));
    }
    found
}

/// Every name of a medium in `source`.
fn hits(source: &str, lang: Lang) -> Vec<Hit> {
    let Code { mut text, strings } = read_code(source, lang);
    let mut found = Vec::new();
    for (from, to) in strings {
        let whole = String::from_utf8_lossy(&text[from..to]).into_owned();
        // A bundled asset of the app's own (its mark, an icon) carries `.png` without knowing a catalog medium.
        if lang == Lang::Dart
            && whole.starts_with("assets/")
            && whole.ends_with(".png")
            && !whole.contains(char::is_whitespace)
        {
            blank(&mut text, to - 4, to);
        }
        if KEYS.contains(&whole.as_str()) {
            found.push(Hit {
                line: line_of(&text, from),
                what: whole,
            });
        }
        for (start, end, neutral) in types_in(&text[from..to]) {
            let (start, end) = (from + start, from + end);
            if !neutral {
                let what = String::from_utf8_lossy(&text[start..end]).to_ascii_lowercase();
                found.push(Hit {
                    line: line_of(&text, start),
                    what,
                });
            }
            // Counted once, as a type: its halves are not counted again as words.
            blank(&mut text, start, end);
        }
    }
    let in_name = |b: u8| is_word(b) || b == b'-';
    let mut i = 0;
    while i < text.len() {
        if !in_name(text[i]) {
            i += 1;
            continue;
        }
        let end = i + text[i..].iter().take_while(|&&b| in_name(b)).count();
        let words = words(&text[i..end]);
        let mut at = 0;
        while at < words.len() {
            let term = (1..=3.min(words.len() - at)).rev().find_map(|n| {
                let name: String = words[at..at + n].iter().map(|(_, w)| w.as_str()).collect();
                let term = TERMS.contains(&name.as_str())
                    || (lang == Lang::Rust && RUST_TERMS.contains(&name.as_str()));
                term.then_some((name, n))
            });
            let Some((what, n)) = term else {
                at += 1;
                continue;
            };
            // A widget's second line is its `subtitle`; a film's are `subtitles`.
            if !(lang == Lang::Dart && what == "subtitle") {
                found.push(Hit {
                    line: line_of(&text, i + words[at].0),
                    what,
                });
            }
            at += n;
        }
        i = end;
    }
    found.sort_by_key(|hit| hit.line);
    found
}

/// A library a manifest asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Dependency {
    /// The name the manifest gives it.
    name: String,
    /// Its package, when renamed, and `name` otherwise.
    package: String,
    /// Its path, when the manifest gives one.
    path: Option<String>,
}

/// The quoted value of `key` in an inline table's text.
fn quoted<'a>(value: &'a str, key: &str) -> Option<&'a str> {
    let (_, rest) = value.split_once(key)?;
    rest.trim_start()
        .strip_prefix('=')?
        .trim_start()
        .strip_prefix('"')?
        .split('"')
        .next()
}

/// The libraries `manifest` asks for in the tables `wanted` accepts.
fn dependencies(manifest: &str, wanted: fn(&str) -> bool) -> Vec<Dependency> {
    let mut found: Vec<Dependency> = Vec::new();
    // Inside a wanted table, and inside the table of one library of it (`[dependencies.<name>]`).
    let (mut table, mut single) = (false, false);
    for line in manifest.lines().map(str::trim) {
        if line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            let header = line.trim_matches(['[', ']']);
            table = wanted(header);
            single = false;
            if let Some((before, name)) = header.rsplit_once('.')
                && wanted(before)
            {
                (table, single) = (false, true);
                found.push(Dependency {
                    name: name.to_string(),
                    package: name.to_string(),
                    path: None,
                });
            }
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if table {
            let name = key.split('.').next().unwrap_or_default().to_string();
            found.push(Dependency {
                package: quoted(value, "package").unwrap_or(&name).to_string(),
                path: quoted(value, "path").map(str::to_string),
                name,
            });
        } else if single && let Some(last) = found.last_mut() {
            match key {
                "package" => last.package = quoted(line, "package").unwrap_or_default().to_string(),
                "path" => last.path = quoted(line, "path").map(str::to_string),
                _ => {}
            }
        }
    }
    found
}

/// A manifest's tables of libraries that reach what is built, not only its tests.
fn built_table(header: &str) -> bool {
    let last = header.rsplit('.').next().unwrap_or(header);
    header != "workspace.dependencies" && (last == "dependencies" || last == "build-dependencies")
}

/// The refused libraries `manifest` asks for; one it takes from the workspace is read there.
fn refused(manifest: &str, workspace: &str) -> Vec<String> {
    let shared = dependencies(workspace, |header| header == "workspace.dependencies");
    let named = |name: &str| {
        REFUSED.iter().any(|entry| match entry.strip_suffix('*') {
            Some(start) => name.starts_with(start),
            None => name == *entry,
        })
    };
    dependencies(manifest, built_table)
        .into_iter()
        .map(|asked| {
            let from_workspace = shared.iter().find(|s| s.name == asked.name);
            match from_workspace {
                Some(shared) if asked.path.is_none() && asked.package == asked.name => {
                    shared.clone()
                }
                _ => asked,
            }
        })
        .filter(|d| named(&d.package) || d.path.as_ref().is_some_and(|p| p.contains("providers/")))
        .map(|d| d.package)
        .collect()
}

/// What one part holds: its names by file, and the refused libraries it asks for.
#[derive(Debug, Default)]
struct Found {
    files: BTreeMap<String, Vec<Hit>>,
    dependencies: Vec<String>,
}

impl Found {
    fn names(&self) -> usize {
        self.files.values().map(Vec::len).sum()
    }
}

/// Every file under `dir` ending in `.extension`, less the folders `skip` names.
fn sources(dir: &Path, extension: &str, skip: &[PathBuf], out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if skip.contains(&path) {
            continue;
        }
        if path.is_dir() {
            sources(&path, extension, skip, out);
        } else if path.extension().is_some_and(|e| e == extension) {
            out.push(path);
        }
    }
}

fn read_into(found: &mut Found, root: &Path, files: Vec<PathBuf>, lang: Lang) {
    for file in files {
        let text = fs::read_to_string(&file).expect("a source file");
        let hits = hits(&text, lang);
        if !hits.is_empty() {
            let name = file.strip_prefix(root).expect("a file of the repository");
            let name = name.to_string_lossy().replace('\\', "/");
            found.files.insert(name, hits);
        }
    }
}

/// Every part of the repository at `root`: each crate under `crates/` but `areyto-kit`, and the app.
fn scan(root: &Path) -> BTreeMap<String, Found> {
    let workspace = fs::read_to_string(root.join("Cargo.toml")).unwrap_or_default();
    let mut parts = BTreeMap::new();
    for entry in fs::read_dir(root.join("crates"))
        .expect("the crates")
        .flatten()
    {
        let dir = entry.path();
        let name = entry.file_name().to_string_lossy().into_owned();
        let Ok(manifest) = fs::read_to_string(dir.join("Cargo.toml")) else {
            continue;
        };
        if name == "areyto-kit" {
            continue;
        }
        let mut found = Found {
            dependencies: refused(&manifest, &workspace),
            ..Found::default()
        };
        let mut files = Vec::new();
        let skip = [dir.join("tests"), dir.join("target")];
        sources(&dir, "rs", &skip, &mut files);
        read_into(&mut found, root, files, Lang::Rust);
        parts.insert(format!("crates/{name}"), found);
    }
    let lib = root.join("clients/app/lib");
    if lib.is_dir() {
        let mut found = Found::default();
        let mut files = Vec::new();
        sources(&lib, "dart", &[lib.join("players")], &mut files);
        read_into(&mut found, root, files, Lang::Dart);
        parts.insert(String::from("clients/app"), found);
    }
    parts
}

/// Each part's counts, then its files from the heaviest.
fn report(parts: &BTreeMap<String, Found>) -> String {
    let mut out = String::new();
    for (part, found) in parts {
        let _ = writeln!(
            out,
            "{part}: {} names in {} files, {} refused libraries {:?}",
            found.names(),
            found.files.len(),
            found.dependencies.len(),
            found.dependencies
        );
    }
    let mut files: Vec<(&String, &Vec<Hit>)> = parts.values().flat_map(|f| &f.files).collect();
    files.sort_by_key(|(name, hits)| (usize::MAX - hits.len(), name.as_str()));
    for (name, hits) in files {
        let mut names: BTreeMap<&str, usize> = BTreeMap::new();
        for hit in hits {
            *names.entry(&hit.what).or_default() += 1;
        }
        let names: Vec<String> = names.iter().map(|(n, c)| format!("{n} {c}")).collect();
        let _ = writeln!(out, "  {:4} {name}: {}", hits.len(), names.join(", "));
    }
    out
}

/// What is wrong with `parts` against what `held` says is left.
fn judge(parts: &BTreeMap<String, Found>, held: &[Held]) -> Vec<String> {
    let mut wrong = Vec::new();
    for (part, found) in parts {
        let (names, dependencies) = held
            .iter()
            .find(|h| h.part == part)
            .map_or((0, 0), |h| (h.names, h.dependencies));
        let now = found.names();
        if now > names {
            let mut lines = String::new();
            for (file, hits) in &found.files {
                for hit in hits {
                    let _ = write!(lines, "\n    {file}:{}: {}", hit.line, hit.what);
                }
            }
            wrong.push(format!(
                "{part} names a medium {now} times, held at {names}: that knowledge belongs in a provider{lines}"
            ));
        } else if now < names {
            wrong.push(format!(
                "{part} names a medium {now} times: lower its count in HELD from {names}"
            ));
        }
        let now = found.dependencies.len();
        if now > dependencies {
            wrong.push(format!(
                "{part} depends on {:?}, held at {dependencies} libraries that know a medium",
                found.dependencies
            ));
        } else if now < dependencies {
            wrong.push(format!(
                "{part} asks for {now} libraries that know a medium: lower its count in HELD from {dependencies}"
            ));
        }
    }
    for entry in held {
        if !parts.contains_key(entry.part) {
            wrong.push(format!("{} is gone: drop it from HELD", entry.part));
        }
    }
    wrong
}

fn repository() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn nothing_outside_the_providers_names_a_medium_more_than_it_did() {
    let parts = scan(&repository());
    assert!(
        parts.contains_key("crates/areyto-core"),
        "the crates were not found"
    );
    println!("{}", report(&parts));
    let wrong = judge(&parts, HELD);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

// ---- The core is held to nothing already: no type's name, nor a facet only a type fills, as a string. ----

/// Names that would mean the core treats one content type specially.
const TYPE_NAMES: [&str; 7] = ["video", "movie", "album", "nfo", "pcap", "comic", "photo"];

/// Facets content types declare: a source says them through the core without its naming one.
const FACET_NAMES: [&str; 9] = [
    "author",
    "publisher",
    "isbn",
    "camera",
    "lens",
    "aperture",
    "platform",
    "link_type",
    "packets",
];

/// The quoted type and facet names in `text`, case ignored.
fn quoted_type_names(text: &str) -> Vec<&'static str> {
    let lower = text.to_lowercase();
    TYPE_NAMES
        .into_iter()
        .chain(FACET_NAMES)
        .filter(|name| lower.contains(&format!("\"{name}\"")))
        .collect()
}

#[test]
fn the_core_quotes_no_content_type_or_type_facet() {
    let mut files = Vec::new();
    sources(
        &repository().join("crates/areyto-core/src"),
        "rs",
        &[],
        &mut files,
    );
    assert!(!files.is_empty());
    let mut found = Vec::new();
    for file in files {
        let text = fs::read_to_string(&file).expect("a source file");
        for name in quoted_type_names(&text) {
            found.push(format!("{}: \"{name}\"", file.display()));
        }
    }
    assert!(
        found.is_empty(),
        "the core names a content type:\n{}",
        found.join("\n")
    );
}

// ---- The guard on made-up sources. ----

fn names(source: &str, lang: Lang) -> Vec<String> {
    hits(source, lang).into_iter().map(|hit| hit.what).collect()
}

#[test]
fn comments_are_not_read_and_strings_are() {
    let commented = "// mp4\n/// video/mp4\n//! flac\n/* film /* nested pcap */ still a comment: jpeg */\nfn f() {}\n";
    assert_eq!(names(commented, Lang::Rust), Vec::<String>::new());
    assert_eq!(names(commented, Lang::Dart), Vec::<String>::new());
    let strings = "let a = \"// mp4\"; let b = r#\"a \"flac\" /* \"#; let c = br\"cbz\";";
    assert_eq!(names(strings, Lang::Rust), ["mp4", "flac", "cbz"]);
}

#[test]
fn a_quote_in_a_character_or_a_lifetime_does_not_hide_what_follows() {
    let source = "fn f<'a>(x: &'a str) { let q = '\"'; let e = '\\''; let u = 'é'; } // \"mp4\"\nlet r#type = \"mkv\";";
    assert_eq!(names(source, Lang::Rust), ["mkv"]);
}

#[test]
fn dart_strings_are_read_whole() {
    let source = "final a = 'http://x/mp4'; // flac\nfinal b = r'\\'; final c = '''one\n'two' // ogg\n''';\nfinal d = '${m['//'] ?? '}'} webm';";
    assert_eq!(names(source, Lang::Dart), ["mp4", "ogg", "webm"]);
}

#[test]
fn a_name_is_matched_however_it_is_written() {
    let source = "frame_rate frameRate FrameRate MAX_FRAME_RATE \"MPEG-TS\" \"WebP\" Mp4Box H264 \"M3U8\" videoWidth";
    assert_eq!(
        names(source, Lang::Rust),
        [
            "framerate",
            "framerate",
            "framerate",
            "framerate",
            "mpegts",
            "webp",
            "mp4",
            "h264",
            "m3u8",
            "video"
        ]
    );
    assert_eq!(
        names("\"channels\" max_channels channelCount", Lang::Rust),
        ["channels", "maxchannels", "channelcount"]
    );
}

#[test]
fn everyday_words_are_not_names() {
    let source = "let width = widget.height; listen(channels); page.lines(); track; frame; Image::of(picture); camera";
    assert_eq!(names(source, Lang::Rust), Vec::<String>::new());
    // A name must be whole words: `ass` is not in `class`, `game` not in `gamete`.
    assert_eq!(
        names("class gamete videotex soundness", Lang::Rust),
        Vec::<String>::new()
    );
}

#[test]
fn a_widget_subtitle_is_no_medium() {
    let widget = "ListTile(subtitle: Text(a)); final String? subtitle; widget.subtitle";
    assert_eq!(names(widget, Lang::Dart), Vec::<String>::new());
    assert_eq!(names("final subtitles = [];", Lang::Dart), ["subtitles"]);
    assert_eq!(names("subtitle: u32,", Lang::Rust), ["subtitle"]);
}

#[test]
fn an_app_asset_png_is_no_medium() {
    assert_eq!(
        names("const AssetImage('assets/sign-in-ring.png');", Lang::Dart),
        Vec::<String>::new()
    );
    assert_eq!(names("const s = 'other.png';", Lang::Dart), ["png"]);
    assert_eq!(
        names("const s = 'assets/movie.png';", Lang::Dart),
        ["movie"]
    );
    assert_eq!(names("let s = \"assets/mark.png\";", Lang::Rust), ["png"]);
}

#[test]
fn a_height_limit_is_a_picture_s_only_where_no_widget_is() {
    assert_eq!(
        names("max_height MAX_HEIGHT", Lang::Rust),
        ["maxheight", "maxheight"]
    );
    assert_eq!(
        names("BoxConstraints(maxHeight: 4)", Lang::Dart),
        Vec::<String>::new()
    );
}

#[test]
fn a_mime_type_is_counted_once_unless_neutral() {
    let source = "\"video/mp4\" \"image/*\" starts_with(\"audio/\") \"text/x-loom\" \"Application/JSON; charset=utf-8\"";
    assert_eq!(
        names(source, Lang::Rust),
        ["video/mp4", "image/*", "audio/", "text/x-loom"]
    );
    let neutral = "\"application/octet-stream\" \"application/vnd.guatiao.wire\" \"text/html\" \"/api/text/plain/x\" \"a/b\"";
    assert_eq!(names(neutral, Lang::Rust), Vec::<String>::new());
}

#[test]
fn a_manifest_may_ask_for_a_medium_library_only_for_its_tests() {
    let workspace = "[workspace.dependencies]\nserde = \"1\"\nimage = { version = \"0.25\" }\npixels = { package = \"image\", version = \"1\" }\nhelper = { path = \"providers/x/helper\" }\nareyto-kit = { path = \"crates/areyto-kit\" }\n";
    let asks = "[dependencies]\nareyto-kit = { workspace = true }\npixels.workspace = true\nhelper = { workspace = true }\nserde = { workspace = true }\n\n[target.'cfg(unix)'.dependencies.sound]\npackage = \"lofty\"\nversion = \"1\"\n\n[build-dependencies]\ncibucan-media = \"1\"\ncibucan = \"1\"\n";
    assert_eq!(
        refused(asks, workspace),
        ["areyto-kit", "image", "helper", "lofty", "cibucan-media"]
    );
    let tests = "[dependencies]\nserde = \"1\"\n\n[dev-dependencies]\nimage = { workspace = true }\n\n[dev-dependencies.mp4-atom]\nversion = \"1\"\n";
    assert_eq!(refused(tests, workspace), Vec::<String>::new());
}

/// A made-up repository under the system's temporary folder, removed when dropped.
struct Tree(PathBuf);

impl Tree {
    fn new(name: &str, files: &[(&str, &str)]) -> Tree {
        let root = std::env::temp_dir().join(format!("areyto-guard-{}-{name}", std::process::id()));
        for (file, text) in files {
            let path = root.join(file);
            fs::create_dir_all(path.parent().expect("a folder")).expect("a folder");
            fs::write(path, text).expect("a file");
        }
        Tree(root)
    }
}

impl Drop for Tree {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_new_crate_is_read_and_held_to_nothing() {
    let manifest = "[package]\nname = \"areyto-new\"\n";
    let tree = Tree::new(
        "new",
        &[
            ("Cargo.toml", "[workspace]\n"),
            (
                "crates/areyto-new/Cargo.toml",
                "[package]\n[dependencies]\nimage = \"1\"\n",
            ),
            (
                "crates/areyto-new/src/deep/lib.rs",
                "const A: &str = \"video/mp4\";\n",
            ),
            (
                "crates/areyto-new/tests/t.rs",
                "const A: &str = \"flac\";\n",
            ),
            ("crates/areyto-kit/Cargo.toml", manifest),
            ("crates/areyto-kit/src/lib.rs", "const A: &str = \"mp4\";\n"),
            ("clients/app/lib/a.dart", "const a = 'video/webm';\n"),
            ("clients/app/lib/players/p.dart", "const a = 'video/mp4';\n"),
        ],
    );
    let parts = scan(&tree.0);
    assert_eq!(
        parts.keys().collect::<Vec<_>>(),
        ["clients/app", "crates/areyto-new"]
    );
    let wrong = judge(&parts, &[]);
    assert_eq!(wrong.len(), 3, "{wrong:?}");
    assert!(
        wrong[0].contains("clients/app/lib/a.dart:1: video/webm"),
        "{wrong:?}"
    );
    assert!(
        wrong[1].contains("src/deep/lib.rs:1: video/mp4"),
        "{wrong:?}"
    );
    assert!(wrong[2].contains("[\"image\"]"), "{wrong:?}");

    let clean = Tree::new(
        "clean",
        &[
            ("crates/areyto-new/Cargo.toml", manifest),
            (
                "crates/areyto-new/src/lib.rs",
                "//! Video, never named in code.\nconst WIDTH: u32 = 1;\n",
            ),
        ],
    );
    assert_eq!(judge(&scan(&clean.0), &[]), Vec::<String>::new());
}

#[test]
fn a_count_only_goes_down() {
    let tree = Tree::new(
        "count",
        &[
            (
                "crates/areyto-old/Cargo.toml",
                "[dependencies]\nlofty = \"1\"\n",
            ),
            ("crates/areyto-old/src/lib.rs", "fn mp4() {}\nfn mkv() {}\n"),
        ],
    );
    let parts = scan(&tree.0);
    let held = |names, dependencies| {
        [Held {
            part: "crates/areyto-old",
            names,
            dependencies,
        }]
    };
    assert_eq!(judge(&parts, &held(2, 1)), Vec::<String>::new());
    assert!(judge(&parts, &held(1, 1))[0].contains("held at 1"));
    assert!(judge(&parts, &held(3, 1))[0].contains("lower its count in HELD from 3"));
    assert!(judge(&parts, &held(2, 0))[0].contains("held at 0 libraries"));
    assert!(judge(&parts, &held(2, 2))[0].contains("lower its count in HELD from 2"));
    let gone = [Held {
        part: "crates/areyto-gone",
        names: 1,
        dependencies: 0,
    }];
    assert!(
        judge(&parts, &gone)
            .last()
            .expect("a line")
            .contains("is gone")
    );
}
