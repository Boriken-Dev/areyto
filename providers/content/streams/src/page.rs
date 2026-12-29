//! The track facts a person sees on a film or sound item's page.

use areyto_api::codecs;
use areyto_api::guatiao::{FromValue, Map};
use areyto_api::kinds::content_type::{Page, PageItem, PageLine, PageSection};
use areyto_api::shape::{Track, detail, track};

fn get<T: FromValue>(map: &Map, key: &str) -> Option<T> {
    map.get(key).and_then(|value| T::from_value(value).ok())
}

fn number(map: &Map, key: &str) -> Option<u32> {
    get::<u64>(map, key)
        .and_then(|n| u32::try_from(n).ok())
        .or_else(|| get::<f64>(map, key).map(|n| n as u32))
}

fn line(label: &str, text: impl ToString) -> PageLine {
    PageLine {
        label: label.to_string(),
        text: text.to_string(),
    }
}

fn codec(track: &Track) -> Option<String> {
    let codec = track.codec.as_deref().filter(|name| !name.is_empty())?;
    Some(codecs::shown(codec).map_or_else(|| codec.to_ascii_uppercase(), str::to_string))
}

fn resolution(track: &Track) -> Option<&'static str> {
    codecs::resolution(
        number(&track.detail, detail::WIDTH)?,
        number(&track.detail, detail::HEIGHT)?,
    )
}

fn primary<'a>(tracks: &'a [Track], kind: &str) -> Option<&'a Track> {
    let named = || tracks.iter().filter(|track| track.kind == kind);
    named()
        .find(|track| get(&track.detail, detail::DEFAULT).unwrap_or(false))
        .or_else(|| named().next())
}

fn track_lines(track: &Track) -> Vec<PageLine> {
    let d = &track.detail;
    let mut lines = Vec::new();
    lines.extend(codec(track).map(|name| line("Codec", name)));
    for (label, name) in [
        ("Name", detail::NAME),
        ("Language", detail::LANGUAGE),
        ("Profile", detail::PROFILE),
        ("Level", detail::LEVEL),
        ("HDR", detail::HDR),
        ("Codec string", detail::CODECS),
    ] {
        lines.extend(
            get::<String>(d, name)
                .filter(|text| !text.trim().is_empty())
                .map(|text| line(label, text)),
        );
    }
    if let Some((width, height)) = number(d, detail::WIDTH).zip(number(d, detail::HEIGHT)) {
        lines.push(line("Dimensions", format!("{width} × {height}")));
    }
    lines.extend(resolution(track).map(|text| line("Resolution", text)));
    lines.extend(get::<f64>(d, detail::FRAME_RATE).map(|n| line("Frame rate", format!("{n} fps"))));
    lines.extend(
        number(d, detail::CHANNELS)
            .map(|n| line("Channels", format!("{} ({n})", codecs::channels(n)))),
    );
    lines.extend(
        number(d, detail::SAMPLE_RATE)
            .map(|n| line("Sample rate", format!("{} kHz", f64::from(n) / 1_000.0))),
    );
    lines.extend(number(d, detail::BIT_DEPTH).map(|n| line("Bit depth", format!("{n} bit"))));
    lines.extend(
        get::<u64>(d, detail::BIT_RATE).map(|n| line("Bit rate", format!("{} kbps", n / 1_000))),
    );
    lines.extend(
        get::<bool>(d, detail::INTERLACED)
            .map(|yes| line("Scan", if yes { "Interlaced" } else { "Progressive" })),
    );
    for (label, name) in [("Default", detail::DEFAULT), ("Forced", detail::FORCED)] {
        if get(d, name).unwrap_or(false) {
            lines.push(line(label, "Yes"));
        }
    }
    lines
}

/// What a subtitle file's name says of it.
pub(crate) enum Tag {
    Forced,
    Default,
    /// For the hard of hearing.
    Hearing,
    Language(String),
}

/// The tags at the end of a subtitle file's name, without its extension, the last first.
pub(crate) fn tags(stem: &str) -> Vec<Tag> {
    // What follows the name's first part, so a film called `Up` is not read as a language.
    let tags = stem.split_once('.').map_or("", |(_, tags)| tags);
    let mut found = Vec::new();
    let mut language = false;
    for tag in tags.rsplit('.') {
        let tag = tag.to_ascii_lowercase();
        found.push(match tag.as_str() {
            "forced" => Tag::Forced,
            "default" => Tag::Default,
            "sdh" | "cc" => Tag::Hearing,
            lang if (2..=3).contains(&lang.len())
                && lang.bytes().all(|b| b.is_ascii_alphabetic())
                && !language =>
            {
                language = true;
                Tag::Language(tag.clone())
            }
            _ => break,
        });
    }
    found
}

/// Lays out the file, its tracks and the files beside it in words.
pub fn page(item: PageItem) -> Page {
    let mut page = Page::default();
    let stream = item
        .item
        .shape
        .as_ref()
        .and_then(|shape| shape.stream.as_ref());
    let tracks = stream.map_or(&[][..], |stream| stream.tracks.as_slice());
    let video = primary(tracks, track::VIDEO);
    if let Some(video) = video {
        page.badges.extend(resolution(video).map(str::to_string));
        page.badges.extend(codec(video));
        page.badges
            .extend(get::<String>(&video.detail, detail::HDR));
    }
    if let Some(audio) = primary(tracks, track::AUDIO) {
        let layout = number(&audio.detail, detail::CHANNELS).map(codecs::channels);
        let sound = [codec(audio), layout]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" ");
        if !sound.is_empty() {
            page.badges.push(sound);
        }
        if video.is_none()
            && let Some((depth, rate)) = number(&audio.detail, detail::BIT_DEPTH)
                .zip(number(&audio.detail, detail::SAMPLE_RATE))
        {
            page.badges
                .push(format!("{depth}-bit {} kHz", f64::from(rate) / 1_000.0));
        }
    }
    let mut file = Vec::new();
    if let Some(format) = item.item.format.as_deref() {
        // What the node's table of formats has no name for.
        let name = codecs::format(format).unwrap_or(match format {
            "video/mpeg" => "MPEG-PS",
            other => other,
        });
        file.push(line("Format", name));
        if page.badges.is_empty() {
            page.badges.push(name.to_string());
        }
    }
    file.extend(item.size.map(|size| line("Size", format!("{size} bytes"))));
    if let Some(ms) = stream.and_then(|stream| stream.duration_ms) {
        file.push(line(
            "Duration",
            format!("{}:{:02}", ms / 60_000, ms / 1_000 % 60),
        ));
        if let Some(bytes) = item.size
            && ms > 0
        {
            file.push(line(
                "Bit rate",
                format!("{} kbps", bytes.saturating_mul(8) / ms),
            ));
        }
    }
    if !file.is_empty() {
        page.sections.push(PageSection {
            title: "File".to_string(),
            lines: file,
        });
    }
    for (kind, name) in [
        (track::VIDEO, "Picture"),
        (track::AUDIO, "Sound"),
        (track::SUBTITLE, "Subtitles"),
    ] {
        for (at, track) in tracks.iter().filter(|track| track.kind == kind).enumerate() {
            page.sections.push(PageSection {
                title: format!("{name} {}", at + 1),
                lines: track_lines(track),
            });
        }
    }
    for filename in &item.beside {
        if let Some((stem, extension)) = filename.rsplit_once('.')
            && let Some(codec) = codecs::subtitle_file(extension)
        {
            let mut lines = vec![
                line("File", filename),
                line("Codec", codecs::shown(codec).unwrap_or(codec)),
            ];
            for tag in tags(stem) {
                match tag {
                    Tag::Forced => lines.push(line("Forced", "Yes")),
                    Tag::Default => lines.push(line("Default", "Yes")),
                    Tag::Hearing => {}
                    Tag::Language(language) => lines.push(line("Language", language)),
                }
            }
            page.sections.push(PageSection {
                title: "External subtitles".to_string(),
                lines,
            });
        }
    }
    page
}

#[cfg(test)]
mod tests {
    use areyto_api::models::ItemRecord;

    use super::*;

    #[test]
    fn a_subtitle_file_says_its_language_and_marks_after_the_name() {
        let said = |name: &str| {
            let found = page(PageItem {
                item: ItemRecord::default(),
                own: Vec::new(),
                beside: vec![name.to_string()],
                size: None,
            });
            let section = found
                .sections
                .into_iter()
                .find(|section| section.title == "External subtitles")
                .expect(name);
            section
                .lines
                .into_iter()
                .skip(2)
                .map(|line| format!("{}: {}", line.label, line.text))
                .collect::<Vec<_>>()
        };
        assert_eq!(said("Film.en.forced.srt"), ["Forced: Yes", "Language: en"]);
        assert_eq!(said("Film.2010.spa.sdh.srt"), ["Language: spa"]);
        assert!(said("Up.srt").is_empty());
        assert!(said("Film.srt").is_empty());
    }
}
