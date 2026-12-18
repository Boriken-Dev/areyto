//! Well-known formats: MIME types with their parameters, as strings.
//!
//! A format is any MIME type; these are the spellings shared by more than one extension. A pattern ends in `/*`
//! (`image/*`) and matches every subtype.

/// A classic libpcap capture.
pub const PCAP: &str = "application/vnd.tcpdump.pcap";
/// A pcapng capture.
pub const PCAPNG: &str = "application/x-pcapng";
/// One flow of a capture per line, as JSON.
pub const FLOWS_NDJSON: &str = "application/x-ndjson; schema=areyto.flows";
/// A comic book archive (CBZ).
pub const CBZ: &str = "application/vnd.comicbook+zip";
/// A comic book archive (CBR).
pub const CBR: &str = "application/vnd.comicbook-rar";
/// An EPUB book.
pub const EPUB: &str = "application/epub+zip";
/// A PDF document.
pub const PDF: &str = "application/pdf";
/// JPEG.
pub const JPEG: &str = "image/jpeg";
/// PNG.
pub const PNG: &str = "image/png";
/// SVG.
pub const SVG: &str = "image/svg+xml";
/// MP4.
pub const MP4: &str = "video/mp4";
/// Matroska.
pub const MKV: &str = "video/x-matroska";
/// Text in UTF-8.
pub const TEXT_UTF8: &str = "text/plain; charset=utf-8";
/// The test format the mocks read and write.
pub const MOCK: &str = "text/x-mock";
/// The test format the mock converter writes: the mock format in capitals.
pub const MOCK_UPPER: &str = "text/x-mock-upper";

/// Whether `format` is matched by `pattern`: equal, ignoring parameters the pattern does not name and the case of
/// the type, or under a `type/*` pattern, or `*`.
///
/// ```
/// use areyto_api::formats::matches;
/// assert!(matches("image/*", "image/jpeg"));
/// assert!(matches("text/plain", "text/plain; charset=utf-8"));
/// assert!(!matches("text/plain; charset=utf-8", "text/plain"));
/// assert!(!matches("image/*", "video/mp4"));
/// ```
pub fn matches(pattern: &str, format: &str) -> bool {
    let (p_type, p_params) = split(pattern);
    let (f_type, f_params) = split(format);
    let type_matches = p_type == "*"
        || p_type.eq_ignore_ascii_case(&f_type)
        || p_type.strip_suffix("/*").is_some_and(|major| {
            f_type
                .split('/')
                .next()
                .is_some_and(|m| m.eq_ignore_ascii_case(major))
        });
    type_matches && p_params.iter().all(|p| f_params.contains(p))
}

/// The type and its parameters, trimmed, each parameter as `name=value` with the name in lowercase.
fn split(format: &str) -> (String, Vec<String>) {
    let mut parts = format.split(';');
    let kind = parts.next().unwrap_or_default().trim().to_string();
    let params = parts
        .filter_map(|p| {
            let (name, value) = p.split_once('=')?;
            Some(format!(
                "{}={}",
                name.trim().to_ascii_lowercase(),
                value.trim().trim_matches('"')
            ))
        })
        .collect();
    (kind, params)
}
