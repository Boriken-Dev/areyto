//! Data a provider needs but areyto does not ship (a model, a database, a runtime), fetched once
//! from a pinned address: the file is kept only when its SHA-256 and size are the ones pinned.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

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
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent)?;
    }
    let part = partial(dest);
    let result = download(pin, &part);
    match result {
        Ok(()) => {
            fs::rename(&part, dest)?;
            Ok(Fetched::Downloaded)
        }
        Err(e) => {
            let _ = fs::remove_file(&part);
            Err(e)
        }
    }
}

fn download(pin: &Pinned<'_>, part: &Path) -> io::Result<()> {
    let mut response = ureq::get(pin.url)
        .call()
        .map_err(|e| io::Error::other(format!("{}: {e}", pin.url)))?;
    // One byte past the pinned size is enough to know the file is not the pinned one.
    let mut body = response
        .body_mut()
        .with_config()
        .limit(pin.size + 1)
        .reader();
    let mut out = File::create(part)?;
    let mut hasher = Sha256::new();
    let mut buf = vec![0u8; 64 * 1024];
    let mut size = 0u64;
    loop {
        let n = match body.read(&mut buf) {
            Ok(n) => n,
            // The body limit: more bytes than pinned.
            Err(_) if size > pin.size => break,
            Err(e) => return Err(e),
        };
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
        out.write_all(&buf[..n])?;
        size += n as u64;
        if size > pin.size {
            break;
        }
    }
    out.sync_all()?;
    let digest = hex(&hasher.finalize());
    if size != pin.size || digest != pin.sha256 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "{}: expected {} bytes with SHA-256 {}, got {}{size} bytes with SHA-256 {digest}",
                pin.url,
                pin.size,
                pin.sha256,
                if size > pin.size { "more than " } else { "" }
            ),
        ));
    }
    Ok(())
}
