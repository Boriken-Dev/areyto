//! Data a provider needs but areyto does not ship (a model, a database, a runtime), fetched once
//! from a pinned address: the file is kept only when its SHA-256 and size are the ones pinned. Requests go out as
//! [`crate::http`] says: the system's trust, the system's proxy.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use sha2::{Digest, Sha256};
use ureq::config::Config;

use crate::http::{self, plain};

/// What every request here is sent with, made at the first one: reading the system's authorities is slow, and what is
/// remembered of a proxy that failed serves the next request.
static AGENT: OnceLock<ureq::Agent> = OnceLock::new();

/// [`AGENT`]; a failure to make it is not kept, so the next request tries again.
fn agent() -> io::Result<&'static ureq::Agent> {
    if let Some(agent) = AGENT.get() {
        return Ok(agent);
    }
    let made = http::agent(Config::default())?;
    Ok(AGENT.get_or_init(|| made))
}

/// A `GET` of `url` answered with a success, `bearer` its key when given; an error names `url` without its query.
fn get(url: &str, bearer: Option<&str>) -> io::Result<ureq::http::Response<ureq::Body>> {
    let failed = |why: String| io::Error::other(format!("{}: {why}", shown(url)));
    let mut request = agent().map_err(|e| failed(e.to_string()))?.get(url);
    if let Some(key) = bearer {
        request = request.header("Authorization", &format!("Bearer {key}"));
    }
    request.call().map_err(|e| failed(plain(&e)))
}

/// A file at a fixed address, with the digest and size it must have.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pinned<'a> {
    /// Where it is fetched from: `https://`, or `http://` for a test.
    pub url: &'a str,
    /// Its SHA-256, in lowercase hex.
    pub sha256: &'a str,
    /// Its size in bytes.
    pub size: u64,
}

/// What [`fetch`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Fetched {
    /// The file was already there with the pinned digest; nothing was downloaded.
    Kept,
    /// The file was downloaded and checked.
    Downloaded,
}

/// The SHA-256 of what `reader` holds, in lowercase hex, and its size.
pub fn sha256(mut reader: impl Read) -> io::Result<(String, u64)> {
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut size = 0u64;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        size += n as u64;
    }
    Ok((hex(&hasher.finalize()), size))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether the file at `path` is the pinned one.
pub fn verify(pin: &Pinned<'_>, path: &Path) -> io::Result<bool> {
    let (digest, size) = sha256(File::open(path)?)?;
    Ok(size == pin.size && digest == pin.sha256)
}

fn partial(dest: &Path) -> PathBuf {
    let mut name = dest.file_name().unwrap_or_default().to_os_string();
    name.push(".part");
    dest.with_file_name(name)
}

/// Makes `dest` the pinned file: kept when it already is, else downloaded beside it, checked, and
/// moved into place. A download of the wrong size or digest is deleted and is an `InvalidData`
/// error naming both digests; `dest` is never left holding anything but the pinned file.
pub fn fetch(pin: &Pinned<'_>, dest: &Path) -> io::Result<Fetched> {
    if dest.is_file() && verify(pin, dest)? {
        return Ok(Fetched::Kept);
    }
    into_place(dest, |part| {
        // One byte past the pinned size is enough to know the file is not the pinned one.
        let (digest, size) = download(pin.url, part, pin.size + 1)?;
        if size != pin.size || digest != pin.sha256 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!(
                    "{}: expected {} bytes with SHA-256 {}, got {}{size} bytes with SHA-256 {digest}",
                    shown(pin.url),
                    pin.size,
                    pin.sha256,
                    if size > pin.size { "more than " } else { "" }
                ),
            ));
        }
        Ok(())
    })?;
    Ok(Fetched::Downloaded)
}

/// A file published only as its latest version (a data set regenerated daily), which no digest
/// can pin: at most `max_size` bytes are accepted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Latest<'a> {
    /// Where it is fetched from.
    pub url: &'a str,
    /// The most bytes it may have.
    pub max_size: u64,
}

/// Downloads the latest version of a file into `dest`, replacing what was there only when the
/// whole download arrived, and answers its SHA-256 and size so they can be recorded. A body past
/// `max_size` is deleted and is an `InvalidData` error.
pub fn fetch_latest(file: &Latest<'_>, dest: &Path) -> io::Result<(String, u64)> {
    let mut found = (String::new(), 0);
    into_place(dest, |part| {
        let (digest, size) = download(file.url, part, file.max_size + 1)?;
        if size > file.max_size {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("{}: more than {} bytes", shown(file.url), file.max_size),
            ));
        }
        found = (digest, size);
        Ok(())
    })?;
    Ok(found)
}

/// Runs `write` on `<dest>.part` and moves it to `dest` when it succeeds; deletes it when not.
fn into_place(dest: &Path, write: impl FnOnce(&Path) -> io::Result<()>) -> io::Result<()> {
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let part = partial(dest);
    match write(&part) {
        Ok(()) => fs::rename(&part, dest),
        Err(e) => {
            let _ = fs::remove_file(&part);
            Err(e)
        }
    }
}

/// The body of a `GET` of `url`, sent with `bearer` as its `Authorization` when given, read as it
/// arrives with no limit on its size: for a stream the caller bounds itself (a play target reading
/// its ticketed input).
///
/// # Errors
///
/// When the request fails or the answer is not a success, naming the URL without its query, and never the key.
pub fn open(url: &str, bearer: Option<&str>) -> io::Result<impl Read + Send + 'static + use<>> {
    Ok(get(url, bearer)?
        .into_body()
        .into_with_config()
        .limit(u64::MAX)
        .reader())
}

/// `url` without its query, as an error names it: a query can carry a ticket.
fn shown(url: &str) -> &str {
    url.split_once('?').map_or(url, |(path, _)| path)
}

/// Downloads `url` into `part`, reading at most `limit` bytes, and answers its digest and size.
fn download(url: &str, part: &Path, limit: u64) -> io::Result<(String, u64)> {
    let mut response = get(url, None)?;
    let mut body = response.body_mut().with_config().limit(limit).reader();
    let mut out = File::create(part)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut size = 0u64;
    loop {
        let n = match body.read(&mut buf) {
            Ok(n) => n,
            // The body limit was reached: the caller sees a size at the limit.
            Err(_) if size >= limit => break,
            Err(e) => return Err(e),
        };
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        out.write_all(&buf[..n])?;
        size += n as u64;
        if size >= limit {
            break;
        }
    }
    out.sync_all()?;
    Ok((hex(&hasher.finalize()), size))
}
