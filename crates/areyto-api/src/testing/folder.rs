//! A folder for a test's files.

use core::ops::Deref;
use core::sync::atomic::{AtomicU64, Ordering};
use std::path::{Path, PathBuf};

/// Tells apart the folders one process makes.
static MADE: AtomicU64 = AtomicU64::new(0);

/// A folder of a test's own under the system's temporary folder: empty when made, and gone with what it holds when
/// dropped, so also when the test fails. It is read as its [`Path`].
#[derive(Debug)]
pub struct Folder(PathBuf);

impl Folder {
    /// A new folder, with `name` in its name.
    ///
    /// # Panics
    ///
    /// When it cannot be made.
    pub fn new(name: &str) -> Folder {
        let made = MADE.fetch_add(1, Ordering::Relaxed);
        let path =
            std::env::temp_dir().join(format!("areyto-{name}-{}-{made}", std::process::id()));
        // What a process of the same number left when it was killed.
        let _ = std::fs::remove_dir_all(&path);
        std::fs::create_dir_all(&path)
            .unwrap_or_else(|e| panic!("no folder {}: {e}", path.display()));
        Folder(path)
    }
}

impl Deref for Folder {
    type Target = Path;

    fn deref(&self) -> &Path {
        &self.0
    }
}

impl AsRef<Path> for Folder {
    fn as_ref(&self) -> &Path {
        &self.0
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_its_own_and_goes_with_what_it_holds_when_a_test_fails() {
        let (one, two) = (Folder::new("same"), Folder::new("same"));
        assert_ne!(*one, *two);
        let kept = one.to_path_buf();
        let failed = std::panic::catch_unwind(move || {
            std::fs::write(one.join("file"), b"x").expect("written");
            panic!("a test that fails");
        });
        assert!(failed.is_err());
        assert!(!kept.exists() && two.is_dir());
    }
}
