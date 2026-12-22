//! A ZIP archive read through `std::io`, with bounded entries.

use std::io::{Read, Seek};

use areyto_api::error;
use areyto_api::guatiao::library::ProviderError;
use areyto_kit::{from_io, thumbnail};
use zip::ZipArchive;
use zip::result::ZipError;

/// The largest entry read as text: a package document, a navigation document, `ComicInfo.xml`.
pub const MAX_ENTRY: u64 = 4 * 1024 * 1024;

fn zip_error(e: ZipError) -> ProviderError {
    match e {
        ZipError::Io(e) => from_io(&e),
        ZipError::FileNotFound => error::not_found("no such entry in the archive"),
        e => error::bad_value(&format!("not a readable ZIP archive: {e}")),
    }
}

/// An open archive.
pub struct Archive<R: Read + Seek> {
    zip: ZipArchive<R>,
}

impl<R: Read + Seek> Archive<R> {
    pub fn open(reader: R) -> Result<Archive<R>, ProviderError> {
        Ok(Archive {
            zip: ZipArchive::new(reader).map_err(zip_error)?,
        })
    }

    /// Every file's name, folders left out.
    pub fn names(&self) -> Vec<String> {
        self.zip
            .file_names()
            .filter_map(Result::ok)
            .filter(|n| !n.ends_with('/'))
            .map(|n| n.into_owned())
            .collect()
    }

    /// The name of the entry matching `name` with case ignored, when there is one.
    pub fn find(&self, name: &str) -> Option<String> {
        self.names()
            .into_iter()
            .find(|n| n.eq_ignore_ascii_case(name))
    }

    /// An entry as UTF-8 text; `refused` over `MAX_ENTRY` bytes.
    pub fn text(&mut self, name: &str) -> Result<String, ProviderError> {
        let entry = self.zip.by_name(name).map_err(zip_error)?;
        if entry.size() > MAX_ENTRY {
            return Err(error::refused("an archive entry larger than 4 MiB"));
        }
        let mut bytes = Vec::new();
        entry
            .take(MAX_ENTRY + 1)
            .read_to_end(&mut bytes)
            .map_err(|e| from_io(&e))?;
        if bytes.len() as u64 > MAX_ENTRY {
            return Err(error::refused("an archive entry larger than 4 MiB"));
        }
        String::from_utf8(bytes).map_err(|_| error::bad_value("an archive entry that is not UTF-8"))
    }

    /// An entry's bytes; `refused` over `max` bytes.
    pub fn bytes(&mut self, name: &str, max: u64) -> Result<Vec<u8>, ProviderError> {
        let entry = self.zip.by_name(name).map_err(zip_error)?;
        if entry.size() > max {
            return Err(error::refused(&format!(
                "an archive entry larger than {max} bytes"
            )));
        }
        thumbnail::read_capped(entry, max)
    }
}

/// `href` resolved against the folder of `base`, both archive paths, with `%XX` escapes and
/// `.`/`..` steps resolved and any `#fragment` dropped.
pub fn resolve(base: &str, href: &str) -> String {
    let href = href.split('#').next().unwrap_or("");
    let mut parts: Vec<String> = match base.rsplit_once('/') {
        Some((folder, _)) => folder.split('/').map(String::from).collect(),
        None => Vec::new(),
    };
    for part in decode(href).split('/') {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            p => parts.push(p.to_string()),
        }
    }
    parts.join("/")
}

fn decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let hex = |b: u8| (b as char).to_digit(16);
        match (
            bytes[i],
            bytes.get(i + 1).copied().and_then(hex),
            bytes.get(i + 2).copied().and_then(hex),
        ) {
            (b'%', Some(hi), Some(lo)) => {
                out.push(u8::try_from(hi * 16 + lo).unwrap_or(b'?'));
                i += 3;
            }
            (b, _, _) => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Names compared as people read them: runs of digits by value, so `page2` comes before `page10`.
pub fn natural(a: &str, b: &str) -> core::cmp::Ordering {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    loop {
        match (a.first(), b.first()) {
            (None, None) => return core::cmp::Ordering::Equal,
            (None, _) => return core::cmp::Ordering::Less,
            (_, None) => return core::cmp::Ordering::Greater,
            (Some(x), Some(y)) if x.is_ascii_digit() && y.is_ascii_digit() => {
                let run = |s: &[u8]| s.iter().take_while(|c| c.is_ascii_digit()).count();
                let (na, nb) = (run(a), run(b));
                let trim = |s: &[u8]| -> Vec<u8> {
                    let t: Vec<u8> = s.iter().copied().skip_while(|c| *c == b'0').collect();
                    t
                };
                let (da, db) = (trim(&a[..na]), trim(&b[..nb]));
                let order = da
                    .len()
                    .cmp(&db.len())
                    .then_with(|| da.cmp(&db))
                    .then_with(|| na.cmp(&nb));
                if order != core::cmp::Ordering::Equal {
                    return order;
                }
                a = &a[na..];
                b = &b[nb..];
            }
            (Some(x), Some(y)) => {
                let order = x.to_ascii_lowercase().cmp(&y.to_ascii_lowercase());
                if order != core::cmp::Ordering::Equal {
                    return order;
                }
                a = &a[1..];
                b = &b[1..];
            }
        }
    }
}
