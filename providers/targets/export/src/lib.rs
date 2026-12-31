//! An item exported to a folder: the play target `export`.
//!
//! It writes the bytes of its ticketed input (the item, or a part's slice as the server cuts it)
//! as a new file in the one folder the operator named (its settings' `folder`, else [`FOLDER_ENV`]). A file is never
//! overwritten, and a name is a plain file name, never a path. Exports into a source go through
//! the core instead, which holds the sources.

#![forbid(unsafe_code)]

extern crate alloc;

use alloc::sync::Arc;
use std::fs::OpenOptions;
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::guatiao::{FromValue, Map, Provider, Schema, ToValue, Value};
use areyto_api::kinds::output::OutputAsk;
use areyto_api::kinds::play_target::{
    Command as PlayCommand, Destination, Fit, PlayRequest, SessionState, TargetInfo,
};
use areyto_api::{PlayEvents, PlaySession, PlayTarget, error, names, needs};
use areyto_kit::feeding::{self, Feeding};

/// The target's id.
pub const ID: &str = "export";

/// The folder exports are written into; unset, the target offers no destination.
pub const FOLDER_ENV: &str = "AREYTO_EXPORT_DIR";

/// The id of its one destination, the folder.
pub const FOLDER: &str = "folder";

/// An export's options.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Options {
    /// The new file's name: letters, digits, `.`, `-`, `_` and spaces, not starting with `.`; the
    /// item's id made such a name when absent.
    pub name: Option<String>,
}

/// How the export target is set up.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct ExportConfig {
    /// The folder exports are written into; absent, the one [`FOLDER_ENV`] names.
    pub folder: Option<String>,
}

/// The export target.
#[derive(Debug, Clone, Provider)]
#[provider(
    PlayTarget,
    crate = ::areyto_api::guatiao,
    id = "areyto_target_export",
    name = "Export to a folder",
    config = ExportConfig
)]
pub struct Export {
    folder: Option<PathBuf>,
}

impl Default for Export {
    /// The folder [`FOLDER_ENV`] names.
    fn default() -> Export {
        Export::new(std::env::var_os(FOLDER_ENV).map(PathBuf::from))
    }
}

impl TryFrom<ExportConfig> for Export {
    type Error = ProviderError;

    /// Its `folder`, else [`FOLDER_ENV`]'s.
    fn try_from(config: ExportConfig) -> Result<Export, ProviderError> {
        Ok(match config.folder {
            Some(folder) => Export::new(Some(PathBuf::from(folder))),
            None => Export::default(),
        })
    }
}

/// Whether `name` is a plain file name this target writes.
fn plain(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 200
        && !name.starts_with('.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_' | ' '))
}

/// `id` as a plain file name: every other character an underscore.
fn name_of(id: &str) -> String {
    let name: String = id
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || matches!(c, '-' | '_') {
                c
            } else {
                '_'
            }
        })
        .take(200)
        .collect();
    if name.is_empty() {
        "export".to_string()
    } else {
        name
    }
}

impl Export {
    /// A target writing into `folder`; `None` offers no destination.
    pub fn new(folder: Option<PathBuf>) -> Export {
        Export { folder }
    }

    fn folder(&self) -> Result<&Path, ProviderError> {
        let folder = self.folder.as_deref().ok_or_else(|| {
            error::unsupported(&format!("no export folder: {FOLDER_ENV} is not set"))
        })?;
        if !folder.is_dir() {
            return Err(error::unsupported(&format!(
                "the export folder {} is not a folder",
                folder.display()
            )));
        }
        Ok(folder)
    }
}

impl PlayTarget for Export {
    fn describe(&self) -> Result<TargetInfo, ProviderError> {
        Ok(TargetInfo {
            id: ID.to_string(),
            title: "Export to a folder".to_string(),
            mode: names::mode::EXPORT.to_string(),
            runs_in: names::runs_in::SERVER.to_string(),
            accepts: Vec::new(),
            output: None,
            needs: vec![needs::FS_WRITE.to_string()],
            right: names::right::EXPORT.to_string(),
            privileged: false,
            options: Options::schema().ok(),
            platforms: Vec::new(),
        })
    }

    fn destinations(&self) -> Result<Vec<Destination>, ProviderError> {
        let folder = self.folder()?;
        let mut detail = Map::new();
        detail.set("folder", Value::from(folder.display().to_string()));
        Ok(vec![Destination {
            id: FOLDER.to_string(),
            name: "The export folder".to_string(),
            kind: names::destination::SOURCE.to_string(),
            detail,
        }])
    }

    /// Any item, as its bytes are.
    fn fit(&self, item: &Map, destination: &str) -> Result<Fit, ProviderError> {
        let _ = item;
        if destination != FOLDER {
            return Ok(Fit {
                reason: Some(format!("no destination '{destination}'")),
                ..Fit::default()
            });
        }
        Ok(Fit {
            ask: Some(OutputAsk::taking(["*"])),
            reason: None,
        })
    }

    fn open(
        &self,
        request: PlayRequest,
        events: Object<dyn PlayEvents>,
    ) -> Result<Object<dyn PlaySession>, ProviderError> {
        if request.destination != FOLDER {
            return Err(error::not_found(&format!(
                "no destination '{}'",
                request.destination
            )));
        }
        let options = Options::from_value(&Value::from(request.options.clone()))
            .map_err(|e| error::bad_value(&format!("the export's options: {e:?}")))?;
        let name = options.name.unwrap_or_else(|| name_of(&request.item.id));
        if !plain(&name) {
            return Err(error::bad_value(&format!(
                "'{name}' is not a plain file name: letters, digits, '.', '-', '_' and spaces"
            )));
        }
        let path = self.folder()?.join(&name);
        if path.exists() {
            return Err(error::refused(&format!(
                "'{name}' is already in the export folder"
            )));
        }
        let fed = Feeding::new();
        let writer = Arc::clone(&fed);
        let url = request.input.url;
        std::thread::Builder::new()
            .name("areyto-export".to_string())
            .spawn(move || feed(&url, &path, &writer, events))
            .map_err(|e| error::internal(&format!("the export could not start: {e}")))?;
        Ok(ExportSession { fed }.into_object())
    }
}

/// Copies `input` into the new file at `path`, answering the bytes written.
fn copy(input: impl Read, path: &Path, fed: &Feeding) -> io::Result<u64> {
    let mut out = OpenOptions::new().write(true).create_new(true).open(path)?;
    let written = feeding::copy(input, &mut out, || fed.cancelled())?;
    out.sync_all()?;
    Ok(written)
}

/// Reads the input and writes it; a failed or cancelled export leaves no file behind.
fn feed(url: &str, path: &Path, fed: &Feeding, mut events: Object<dyn PlayEvents>) {
    fed.playing(&mut *events);
    let outcome = areyto_kit::fetch::open(url, None).and_then(|input| {
        let copied = copy(input, path, fed);
        if copied.is_err() {
            let _ = std::fs::remove_file(path);
        }
        copied
    });
    if let Ok(written) = &outcome {
        let _ = events.progress(*written, *written);
    }
    fed.finish(&mut *events, outcome);
}

/// An export in progress.
pub struct ExportSession {
    fed: Arc<Feeding>,
}

impl core::fmt::Debug for ExportSession {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ExportSession").finish_non_exhaustive()
    }
}

impl PlaySession for ExportSession {
    fn state(&mut self) -> Result<SessionState, ProviderError> {
        Ok(self.fed.state())
    }

    /// `cancel` stops the export and removes what it wrote.
    fn command(&mut self, command: PlayCommand) -> Result<(), ProviderError> {
        self.fed.command("an export", &command).map(drop)
    }
}

/// The README's examples, compiled and run as doctests so they stay true.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
