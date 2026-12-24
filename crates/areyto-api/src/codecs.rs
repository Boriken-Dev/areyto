//! What people call a stream's codec, its channels and its picture size: the one table a page's media info reads,
//! beside the names the content types write in a [`Track`](crate::shape::Track)'s `codec` (`h264`, `ac3`,
//! `subrip`).
//!
//! ```
//! use areyto_api::codecs;
//!
//! assert_eq!(codecs::shown("hevc"), Some("HEVC"));
//! assert_eq!(codecs::shown("eac3"), Some("Dolby Digital Plus"));
//! assert_eq!(codecs::channels(6), "5.1");
//! assert_eq!(codecs::resolution(1920, 800), Some("1080p"));
//! assert_eq!(codecs::subtitle_file("SRT"), Some("subrip"));
//! ```

/// The name a person reads for `codec`, as a track names it (any case); `None` for one this table does not know.
pub fn shown(codec: &str) -> Option<&'static str> {
    let codec = codec.to_ascii_lowercase();
    Some(match codec.as_str() {
        "h264" | "avc" | "avc1" => "H.264",
        "hevc" | "h265" | "hvc1" | "hev1" => "HEVC",
        "av1" | "av01" => "AV1",
        "vp8" => "VP8",
        "vp9" => "VP9",
        "mpeg1" => "MPEG-1",
        "mpeg2" => "MPEG-2",
        "mpeg4" => "MPEG-4",
        "msmpeg4v3" => "MS MPEG-4 v3",
        "vc1" => "VC-1",
        "wmv" | "wmv3" => "WMV",
        "mjpeg" => "Motion JPEG",
        "aac" => "AAC",
        "ac3" => "Dolby Digital",
        "eac3" => "Dolby Digital Plus",
        "truehd" => "Dolby TrueHD",
        "dts" => "DTS",
        "mp3" => "MP3",
        "mp2" => "MP2",
        "opus" => "Opus",
        "vorbis" => "Vorbis",
        "flac" => "FLAC",
        "alac" => "ALAC",
        "pcm" | "pcm_float" => "PCM",
        "subrip" | "srt" => "SRT",
        "ass" => "ASS",
        "ssa" => "SSA",
        "webvtt" | "vtt" => "WebVTT",
        "pgs" | "sup" => "PGS",
        "vobsub" | "sub" | "idx" => "VobSub",
        _ => return None,
    })
}

/// The codec a subtitle file beside a video is in, by its extension (any case), as a track names it: `srt` is
/// `subrip`, `vtt` `webvtt`, `sup` `pgs`, `sub` and `idx` `vobsub`; `None` for a file that holds no subtitles.
pub fn subtitle_file(extension: &str) -> Option<&'static str> {
    Some(match extension.to_ascii_lowercase().as_str() {
        "srt" => "subrip",
        "ass" => "ass",
        "ssa" => "ssa",
        "vtt" => "webvtt",
        "sup" => "pgs",
        "sub" | "idx" => "vobsub",
        _ => return None,
    })
}

/// `channels` as people say them: `Mono`, `Stereo`, `2.1`, `5.1`, `7.1`, else `<n> channels`.
pub fn channels(channels: u32) -> String {
    match channels {
        1 => "Mono".to_string(),
        2 => "Stereo".to_string(),
        3 => "2.1".to_string(),
        6 => "5.1".to_string(),
        7 => "6.1".to_string(),
        8 => "7.1".to_string(),
        n => format!("{n} channels"),
    }
}

/// A picture's size as people name it, by its width and height (a wide film's shorter height still counts by its
/// width): `4K`, `1440p`, `1080p`, `720p`, `576p`, `480p`; `None` below that or when either is 0.
pub fn resolution(width: u32, height: u32) -> Option<&'static str> {
    if width == 0 || height == 0 {
        return None;
    }
    let fits = |w: u32, h: u32| width >= w * 9 / 10 || height >= h * 9 / 10;
    Some(if fits(3840, 2160) {
        "4K"
    } else if fits(2560, 1440) {
        "1440p"
    } else if fits(1920, 1080) {
        "1080p"
    } else if fits(1280, 720) {
        "720p"
    } else if fits(720, 576) && height > 480 {
        "576p"
    } else if fits(640, 480) {
        "480p"
    } else {
        return None;
    })
}

/// The name a person reads for a file's format, by its MIME type (parameters and case ignored): `MKV`, `MP4`, `FLAC`,
/// `EPUB`, `CBZ`, `JPEG`; `None` for one this table does not know.
pub fn format(mime: &str) -> Option<&'static str> {
    let essence = mime
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    Some(match essence.as_str() {
        "video/x-matroska" => "MKV",
        "video/webm" => "WebM",
        "video/mp4" => "MP4",
        "video/quicktime" => "MOV",
        "video/x-msvideo" => "AVI",
        "video/mp2t" => "MPEG-TS",
        "audio/flac" | "audio/x-flac" => "FLAC",
        "audio/mpeg" => "MP3",
        "audio/mp4" | "audio/x-m4a" => "M4A",
        "audio/x-m4b" => "M4B",
        "audio/ogg" => "Ogg",
        "audio/opus" => "Opus",
        "audio/wav" | "audio/x-wav" | "audio/vnd.wave" => "WAV",
        "application/epub+zip" => "EPUB",
        "application/vnd.comicbook+zip" => "CBZ",
        "application/vnd.comicbook-rar" => "CBR",
        "application/pdf" => "PDF",
        "image/jpeg" => "JPEG",
        "image/png" => "PNG",
        "image/gif" => "GIF",
        "image/webp" => "WebP",
        "image/tiff" => "TIFF",
        "image/heic" | "image/heif" => "HEIF",
        "image/avif" => "AVIF",
        "application/vnd.tcpdump.pcap" => "PCAP",
        "application/x-pcapng" => "PCAPNG",
        _ => return None,
    })
}
