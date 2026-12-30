//! Keys and the walk: a key is a path below the root, `/` between components, and the walk visits
//! keys in the order of their components, so it can resume after any key.

use std::fs::{self, File, Metadata};
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};

use areyto_api::error;
use areyto_api::guatiao::library::ProviderError;

/// Refuses a key that could name something outside the root: empty, a leading `/`, a backslash,
/// a NUL, or an empty, `.` or `..` component.
pub fn check(key: &str) -> Result<(), ProviderError> {
    let bad = key.is_empty()
        || key.contains(['\\', '\0'])
        || key
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
        || (cfg!(windows) && key.contains(':'));
    if bad {
        return Err(error::bad_value(
            "a key must be a relative path of plain names joined by '/'",
        ));
    }
    Ok(())
}

/// The path `key` names below `root`, once the key is checked.
pub fn path_of(root: &Path, key: &str) -> Result<PathBuf, ProviderError> {
    check(key)?;
    Ok(key
        .split('/')
        .fold(root.to_path_buf(), |path, part| path.join(part)))
}

/// Whether the file is macOS's own notes on the file beside it (`._photo.jpg`), which it leaves on disks of other
/// kinds: it has that file's extension and none of its bytes.
fn is_apple_double(path: &Path, name: &str, meta: &Metadata) -> bool {
    const MAGIC: [u8; 4] = [0x00, 0x05, 0x16, 0x07];
    let mut start = [0; 4];
    name.starts_with("._")
        && meta.is_file()
        && File::open(path)
            .and_then(|mut file| file.read_exact(&mut start))
            .is_ok_and(|()| start == MAGIC)
}

/// A folder's children that are not symbolic links, by name; those not named in UTF-8 go to `skipped`, as near as text
/// says their names.
fn children(dir: &Path, skipped: &mut dyn FnMut(&str)) -> io::Result<Vec<(String, Metadata)>> {
    let mut found = Vec::new();
    for item in fs::read_dir(dir)? {
        let item = item?;
        let name = match item.file_name().into_string() {
            Ok(name) => name,
            Err(name) => {
                skipped(&name.to_string_lossy());
                continue;
            }
        };
        // A write in progress: its bytes are not the file's until it is renamed into place.
        if name.starts_with('.') && name.ends_with(".part") {
            continue;
        }
        let meta = fs::symlink_metadata(item.path())?;
        if meta.file_type().is_symlink() || is_apple_double(&item.path(), &name, &meta) {
            continue;
        }
        found.push((name, meta));
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(found)
}

/// Visits up to `limit` keys that come after `after` (every key when it is empty), in order. What a folder begun here
/// holds under a name that is no key goes to `skipped`, its folder's key before it.
pub fn walk_after(
    root: &Path,
    after: &str,
    limit: usize,
    visit: &mut dyn FnMut(&str, &Metadata),
    skipped: &mut dyn FnMut(String),
) -> io::Result<()> {
    let after: Vec<&str> = if after.is_empty() {
        Vec::new()
    } else {
        after.split('/').collect()
    };
    let mut left = limit;
    walk_dir(root, "", &after, &mut left, visit, skipped)
}

/// One folder's part of the walk. `after` is what is left of the resume key below this folder:
/// children before its first component are skipped, the one equal to it is not listed again but
/// its folder is descended with the rest, and later ones are visited whole.
fn walk_dir(
    dir: &Path,
    prefix: &str,
    after: &[&str],
    left: &mut usize,
    visit: &mut dyn FnMut(&str, &Metadata),
    skipped: &mut dyn FnMut(String),
) -> io::Result<()> {
    let below = |name: &str| {
        if prefix.is_empty() {
            name.to_owned()
        } else {
            format!("{prefix}/{name}")
        }
    };
    // A folder gone on with told them on the page that began it.
    let begun = after.is_empty();
    let inside = children(dir, &mut |name| {
        if begun {
            skipped(below(name));
        }
    })?;
    for (name, meta) in inside {
        if *left == 0 {
            return Ok(());
        }
        let key = below(&name);
        // A folder comes before its contents, so the resume key's own folders were listed already.
        let (listed, rest): (bool, &[&str]) = match after.split_first() {
            Some((first, _)) if name.as_str() < *first => continue,
            Some((first, rest)) if name.as_str() == *first => (true, rest),
            _ => (false, &[]),
        };
        if !listed {
            visit(&key, &meta);
            *left -= 1;
        }
        if meta.is_dir() {
            walk_dir(&dir.join(&name), &key, rest, left, visit, skipped)?;
        }
    }
    Ok(())
}
