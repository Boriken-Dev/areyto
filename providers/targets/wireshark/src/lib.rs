//! Captures streamed to Wireshark: the play target `wireshark`, and the stream [`stream`] that it
//! and the extcap program `areyto-extcap` write.
//!
//! The target writes only into named pipes that already exist in the folder the operator named
//! ([`PIPES_ENV`]): each is a destination, and Wireshark reads it with `wireshark -k -i <pipe>`.
//! A person never names a path the server writes to.

#![forbid(unsafe_code)]

extern crate alloc;

use alloc::collections::BTreeMap;
use alloc::sync::Arc;
use core::sync::atomic::{AtomicBool, Ordering};
use core::time::Duration;
use std::fs::OpenOptions;
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::Instant;

use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::guatiao::{FromValue, Map, Provider, Schema, ToValue, Value};
use areyto_api::kinds::play_target::{
    Accepts, Command as PlayCommand, Destination, Fit, PlayRequest, SessionState, TargetInfo,
};
use areyto_api::models::ItemRecord;
use areyto_api::{PlayEvents, PlaySession, PlayTarget, error, formats, names, needs};
use areyto_kit::capture::{self, write};

/// The target's id.
pub const ID: &str = "wireshark";

/// The folder of named pipes the target may write into; unset, the target offers no destination.
pub const PIPES_ENV: &str = "AREYTO_WIRESHARK_PIPES";

/// How a stream is timed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pace {
    /// As fast as the reader takes it, the capture's bytes as they are.
    None,
    /// Each frame when the capture recorded it, relative to the first: a pcapng written again.
    Original,
}

impl Pace {
    /// Reads `none` or `original`.
    ///
    /// # Errors
    ///
    /// `bad_value` naming what was not understood.
    pub fn parse(text: &str) -> Result<Pace, ProviderError> {
        match text {
            "none" => Ok(Pace::None),
            "original" => Ok(Pace::Original),
            other => Err(error::bad_value(&format!(
                "'{other}' is not a pace: none or original"
            ))),
        }
    }
}

fn stopped() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "the stream was stopped")
}

/// Writes the capture `input` holds into `out`, answering how many bytes (`Pace::None`) or frames
/// (`Pace::Original`) it wrote. `Pace::None` copies the bytes as they are; `Pace::Original` writes
/// a pcapng, one interface per input interface, each frame at its recorded time after the first,
/// flushed as it goes. `stop` ends it between two writes.
///
/// # Errors
///
/// When `input` or `out` fails; `InvalidData` when the capture cannot be read; `Interrupted` when
/// `stop` was set.
pub fn stream(
    mut input: impl Read + Send,
    pace: Pace,
    out: &mut impl Write,
    stop: &AtomicBool,
) -> io::Result<u64> {
    if pace == Pace::None {
        let mut buffer = vec![0_u8; 64 * 1024];
        let mut written = 0_u64;
        loop {
            if stop.load(Ordering::SeqCst) {
                return Err(stopped());
            }
            let n = match input.read(&mut buffer) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(e),
            };
            out.write_all(&buffer[..n])?;
            written += n as u64;
        }
        out.flush()?;
        return Ok(written);
    }
    let mut header = Vec::new();
    write::section_header(&mut header);
    out.write_all(&header)?;
    out.flush()?;
    let mut declared: BTreeMap<usize, u32> = BTreeMap::new();
    let mut start: Option<((i64, u32), Instant)> = None;
    let mut frames = 0_u64;
    let mut failed = None;
    let walked = capture::frames(input, |frame| {
        if stop.load(Ordering::SeqCst) {
            failed = Some(stopped());
            return false;
        }
        if let Some(at) = frame.at {
            let (first, began) = *start.get_or_insert((at, Instant::now()));
            if let Some(due) = began.checked_add(after(first, at))
                && let Some(wait) = due.checked_duration_since(Instant::now())
            {
                std::thread::sleep(wait);
            }
        }
        let mut block = Vec::with_capacity(frame.data.len() + 64);
        let next = u32::try_from(declared.len()).unwrap_or(u32::MAX);
        let id = *declared.entry(frame.interface).or_insert_with(|| {
            write::interface(&mut block, u16::try_from(frame.link).unwrap_or(0));
            next
        });
        write::packet(&mut block, id, &frame);
        match out.write_all(&block).and_then(|()| out.flush()) {
            Ok(()) => {
                frames += 1;
                true
            }
            Err(e) => {
                failed = Some(e);
                false
            }
        }
    });
    if let Some(e) = failed {
        return Err(e);
    }
    walked.map_err(|stop| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            format!("the capture could not be read: {stop:?}"),
        )
    })?;
    Ok(frames)
}

/// How long after `first` a frame recorded `at` is due; one recorded before it is due at once.
fn after(first: (i64, u32), at: (i64, u32)) -> Duration {
    let nanos = |(s, n): (i64, u32)| i128::from(s) * 1_000_000_000 + i128::from(n);
    let gap = nanos(at) - nanos(first);
    u64::try_from(gap).map_or(Duration::ZERO, Duration::from_nanos)
}

/// A stream's options, as the person chose them.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Options {
    /// [`Pace`]: `original` when absent, as a live capture would arrive; `none` as fast as Wireshark reads.
    pub pace: Option<String>,
}

/// How the Wireshark target is set up.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct WiresharkConfig {
    /// The folder of named pipes a capture may be written into, each made there beforehand; absent, the one
    /// [`PIPES_ENV`] names.
    pub pipes: Option<String>,
}

/// The Wireshark target.
#[derive(Debug, Clone, Provider)]
#[provider(
    PlayTarget,
    crate = ::areyto_api::guatiao,
    id = "areyto_target_wireshark",
    name = "Wireshark",
    config = WiresharkConfig
)]
pub struct Wireshark {
    pipes: Option<PathBuf>,
}

impl Default for Wireshark {
    /// The pipes in the folder [`PIPES_ENV`] names.
    fn default() -> Wireshark {
        Wireshark::new(std::env::var_os(PIPES_ENV).map(PathBuf::from))
    }
}

impl TryFrom<WiresharkConfig> for Wireshark {
    type Error = ProviderError;

    /// Its `pipes`, else [`PIPES_ENV`]'s.
    fn try_from(config: WiresharkConfig) -> Result<Wireshark, ProviderError> {
        Ok(match config.pipes {
            Some(pipes) => Wireshark::new(Some(PathBuf::from(pipes))),
            None => Wireshark::default(),
        })
    }
}

#[cfg(unix)]
fn is_pipe(path: &Path) -> bool {
    use std::os::unix::fs::FileTypeExt as _;
    std::fs::symlink_metadata(path).is_ok_and(|m| m.file_type().is_fifo())
}

#[cfg(not(unix))]
fn is_pipe(_: &Path) -> bool {
    false
}

impl Wireshark {
    /// A target writing into the named pipes in `pipes`; `None` offers no destination.
    pub fn new(pipes: Option<PathBuf>) -> Wireshark {
        Wireshark { pipes }
    }

    /// The named pipes in the folder, by name, sorted.
    fn pipe_names(&self) -> Result<Vec<String>, ProviderError> {
        let dir = self.pipes.as_ref().ok_or_else(|| {
            error::unsupported(&format!(
                "no folder of named pipes: neither this target's `pipes` nor {PIPES_ENV} is set"
            ))
        })?;
        let entries = std::fs::read_dir(dir).map_err(|e| {
            error::unsupported(&format!(
                "the pipes folder {} cannot be read: {e}",
                dir.display()
            ))
        })?;
        let mut names: Vec<String> = entries
            .filter_map(|e| {
                let e = e.ok()?;
                is_pipe(&e.path()).then_some(())?;
                e.file_name().into_string().ok()
            })
            .collect();
        names.sort();
        Ok(names)
    }

    fn pipe(&self, name: &str) -> Result<PathBuf, ProviderError> {
        if !self.pipe_names()?.iter().any(|n| n == name) {
            return Err(error::not_found(&format!(
                "no named pipe '{name}' in the pipes folder"
            )));
        }
        Ok(self
            .pipes
            .as_ref()
            .map(|dir| dir.join(name))
            .unwrap_or_default())
    }
}

fn fits(item: &Map) -> Result<Fit, ProviderError> {
    let record = ItemRecord::from_map(item).map_err(|e| error::bad_value(&format!("{e:?}")))?;
    let format = record.format.as_deref().unwrap_or("");
    let direct = [formats::PCAP, formats::PCAPNG]
        .iter()
        .any(|f| formats::matches(f, format));
    Ok(Fit {
        direct,
        needs_format: (!direct).then(|| formats::PCAPNG.to_string()),
        reason: (!direct).then(|| "Wireshark reads captures".to_string()),
    })
}

impl PlayTarget for Wireshark {
    fn describe(&self) -> Result<TargetInfo, ProviderError> {
        Ok(TargetInfo {
            id: ID.to_string(),
            title: "Open in Wireshark".to_string(),
            mode: names::mode::STREAM.to_string(),
            runs_in: names::runs_in::SERVER.to_string(),
            accepts: vec![Accepts {
                formats: vec![formats::PCAP.to_string(), formats::PCAPNG.to_string()],
                ..Accepts::default()
            }],
            output: None,
            needs: vec![needs::FS_WRITE.to_string()],
            right: names::right::STREAM.to_string(),
            privileged: false,
            options: Options::schema().ok(),
            platforms: vec!["linux".to_string()],
        })
    }

    fn destinations(&self) -> Result<Vec<Destination>, ProviderError> {
        Ok(self
            .pipe_names()?
            .into_iter()
            .map(|name| {
                let path = self
                    .pipes
                    .as_ref()
                    .map(|d| d.join(&name))
                    .unwrap_or_default();
                let mut detail = Map::new();
                detail.set(
                    "command",
                    Value::from(format!("wireshark -k -i {}", path.display())),
                );
                Destination {
                    id: name.clone(),
                    name: format!("Wireshark reading {name}"),
                    kind: names::destination::TOOL.to_string(),
                    detail,
                }
            })
            .collect())
    }

    fn fit(&self, item: &Map, destination: &str) -> Result<Fit, ProviderError> {
        if !self.pipe_names()?.iter().any(|n| n == destination) {
            return Ok(Fit {
                reason: Some(format!("no named pipe '{destination}'")),
                ..Fit::default()
            });
        }
        fits(item)
    }

    fn open(
        &self,
        request: PlayRequest,
        events: Object<dyn PlayEvents>,
    ) -> Result<Object<dyn PlaySession>, ProviderError> {
        let options = Options::from_value(&Value::from(request.options.clone()))
            .map_err(|e| error::bad_value(&format!("the stream's options: {e:?}")))?;
        let pace = Pace::parse(options.pace.as_deref().unwrap_or("original"))?;
        let pipe = self.pipe(&request.destination)?;
        let shared = Arc::new(Shared {
            state: Mutex::new(SessionState::new(names::state::STARTING)),
            stop: AtomicBool::new(false),
            waiting: AtomicBool::new(true),
            pipe,
        });
        let writer = Arc::clone(&shared);
        let url = request.input.url;
        std::thread::Builder::new()
            .name("areyto-wireshark-stream".to_string())
            .spawn(move || feed(&url, pace, &writer, events))
            .map_err(|e| error::internal(&format!("the stream could not start: {e}")))?;
        Ok(StreamSession { shared }.into_object())
    }
}

struct Shared {
    state: Mutex<SessionState>,
    stop: AtomicBool,
    /// Set while the writer waits for a reader to open the pipe.
    waiting: AtomicBool,
    pipe: PathBuf,
}

impl Shared {
    fn set(&self, state: &str, reason: Option<String>) -> SessionState {
        let mut current = self
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if current.state != names::state::ENDED && current.state != names::state::FAILED {
            current.state = state.to_string();
            current.reason = reason;
        }
        current.clone()
    }
}

/// Waits for a reader to open the pipe, then streams the input into it.
fn feed(url: &str, pace: Pace, shared: &Shared, mut events: Object<dyn PlayEvents>) {
    let _ = events.state_changed(shared.set(names::state::STARTING, None));
    let opened = OpenOptions::new().write(true).open(&shared.pipe);
    shared.waiting.store(false, Ordering::SeqCst);
    let outcome = opened.and_then(|mut out| {
        if shared.stop.load(Ordering::SeqCst) {
            return Err(stopped());
        }
        let _ = events.state_changed(shared.set(names::state::PLAYING, None));
        let input = areyto_kit::fetch::open(url, None)?;
        stream(input, pace, &mut out, &shared.stop)
    });
    match outcome {
        Ok(done) => {
            let _ = events.progress(done, done);
            let _ = events.state_changed(shared.set(names::state::ENDED, None));
            let _ = events.ended();
        }
        Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
        Err(e) => {
            let reason = e.to_string();
            let _ = events.state_changed(shared.set(names::state::FAILED, Some(reason.clone())));
            let _ = events.failed(&reason);
        }
    }
}

/// A stream into a named pipe.
pub struct StreamSession {
    shared: Arc<Shared>,
}

impl core::fmt::Debug for StreamSession {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("StreamSession").finish_non_exhaustive()
    }
}

impl StreamSession {
    fn cancel(&self) {
        if self.shared.stop.swap(true, Ordering::SeqCst) {
            return;
        }
        self.shared
            .set(names::state::ENDED, Some("cancelled".to_string()));
        if !self.shared.waiting.load(Ordering::SeqCst) {
            return;
        }
        // A writer still waiting for a reader is let through, to see the stop and close.
        let pipe = self.shared.pipe.clone();
        let _ = std::thread::Builder::new()
            .name("areyto-wireshark-release".to_string())
            .spawn(move || drop(OpenOptions::new().read(true).open(pipe)));
    }
}

impl Drop for StreamSession {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl PlaySession for StreamSession {
    fn state(&mut self) -> Result<SessionState, ProviderError> {
        Ok(self
            .shared
            .state
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone())
    }

    /// `cancel` ends the stream; Wireshark keeps what it read.
    fn command(&mut self, command: PlayCommand) -> Result<(), ProviderError> {
        if command.name != names::command::CANCEL {
            return Err(error::unsupported(&format!(
                "a stream takes only '{}'",
                names::command::CANCEL
            )));
        }
        self.cancel();
        Ok(())
    }
}

/// The README's examples, compiled and run as doctests so they stay true.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
