//! A capture replayed onto a network interface: the play target `replay`.
//!
//! The target never sends a frame itself. It starts the helper `areyto-replay` for the one interface
//! the person chose, reads the capture from its ticketed input, and writes each frame with its time
//! to the helper's standard input ([`wire`]); the helper paces them ([`Timing`]) and alone holds
//! `CAP_NET_RAW`. An interface the operator did not mark isolated is refused unless the person's
//! options name the profile `any`.

#![forbid(unsafe_code)]

pub mod wire;

mod timing;

use alloc::sync::Arc;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::Mutex;

use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::guatiao::{FromValue, Map, Provider, Schema, ToValue, Value};
use areyto_api::kinds::play_target::{
    Accepts, Command as PlayCommand, Destination, Fit, PlayRequest, SessionState, TargetInfo,
};
use areyto_api::models::ItemRecord;
use areyto_api::{PlayEvents, PlaySession, PlayTarget, error, formats, names, needs};
use areyto_kit::capture;

pub use timing::{Pacer, Timing};

extern crate alloc;

/// The target's id.
pub const ID: &str = "replay";

/// The helper's file name, beside the server's program unless [`HELPER_ENV`] names another.
pub const HELPER: &str = "areyto-replay";

/// The helper's path, for an operator who installs it elsewhere.
pub const HELPER_ENV: &str = "AREYTO_REPLAY_HELPER";

/// The interfaces the operator marked isolated, comma-separated: a veth, a tap, a lab namespace's dummy.
pub const ISOLATED_ENV: &str = "AREYTO_REPLAY_ISOLATED";

/// The replay profiles: which interfaces a person lets a replay send on.
pub mod profile {
    /// Only interfaces the operator marked isolated: the default.
    pub const ISOLATED: &str = "isolated";
    /// Any interface this node has, a physical one included.
    pub const ANY: &str = "any";
}

/// A replay's options, as the person chose them.
#[derive(Debug, Clone, Default, PartialEq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Options {
    /// `original` (the capture's gaps), `multiplier=N` (N times faster), `pps=N`, or `top` (as fast as it can).
    pub timing: Option<String>,
    /// [`profile`]: which interfaces it may send on; `isolated` when absent.
    pub profile: Option<String>,
}

/// How the replay target is set up. The helper is a program this node runs, so it is no setting: [`HELPER_ENV`] alone
/// names another.
#[derive(Debug, Clone, Default, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct ReplayConfig {
    /// The network interfaces that are isolated, which a replay may send on by default: a veth, a tap, a lab
    /// namespace's dummy; absent, those [`ISOLATED_ENV`] names.
    pub isolated: Option<Vec<String>>,
}

/// The replay target.
#[derive(Debug, Clone, Provider)]
#[provider(
    PlayTarget,
    crate = ::areyto_api::guatiao,
    id = "areyto_target_replay",
    name = "Capture replay",
    config = ReplayConfig
)]
pub struct Replay {
    helper: PathBuf,
    isolated: Vec<String>,
    interfaces: PathBuf,
}

impl Default for Replay {
    /// The helper beside this program (or at [`HELPER_ENV`]), the isolated interfaces from
    /// [`ISOLATED_ENV`], and this node's interfaces from `/proc/net/dev`.
    fn default() -> Replay {
        let helper = std::env::var_os(HELPER_ENV).map_or_else(
            || {
                std::env::current_exe()
                    .ok()
                    .and_then(|exe| exe.parent().map(|dir| dir.join(HELPER)))
                    .unwrap_or_else(|| PathBuf::from(HELPER))
            },
            PathBuf::from,
        );
        let isolated = std::env::var(ISOLATED_ENV)
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|name| !name.is_empty())
            .map(String::from)
            .collect();
        Replay::new(helper, isolated)
    }
}

impl TryFrom<ReplayConfig> for Replay {
    type Error = ProviderError;

    /// Its `isolated`, else [`ISOLATED_ENV`]'s.
    fn try_from(config: ReplayConfig) -> Result<Replay, ProviderError> {
        let mut replay = Replay::default();
        if let Some(isolated) = config.isolated {
            if let Some(bad) = isolated.iter().find(|name| name.trim().is_empty()) {
                return Err(error::bad_value(&format!(
                    "isolated: {bad:?} is not an interface's name"
                )));
            }
            replay.isolated = isolated;
        }
        Ok(replay)
    }
}

impl Replay {
    /// A replay through the helper at `helper`, `isolated` naming the interfaces the operator marked isolated.
    pub fn new(helper: impl Into<PathBuf>, isolated: Vec<String>) -> Replay {
        Replay {
            helper: helper.into(),
            isolated,
            // `/proc/net` follows the reader's network namespace; `/sys/class/net` shows the one
            // `/sys` was mounted in.
            interfaces: PathBuf::from("/proc/net/dev"),
        }
    }

    /// Reads this node's interfaces from `file`, laid out as `/proc/net/dev`: a line per interface
    /// starting `name:`; its header lines have no colon.
    #[must_use]
    pub fn with_interfaces(mut self, file: impl Into<PathBuf>) -> Replay {
        self.interfaces = file.into();
        self
    }

    fn interface_names(&self) -> Result<Vec<String>, ProviderError> {
        let text = std::fs::read_to_string(&self.interfaces).map_err(|e| {
            error::unsupported(&format!(
                "this node lists no network interfaces at {}: {e}",
                self.interfaces.display()
            ))
        })?;
        let mut names: Vec<String> = text
            .lines()
            .filter_map(|line| line.split_once(':'))
            .map(|(name, _)| name.trim().to_string())
            .filter(|name| !name.is_empty())
            .collect();
        names.sort();
        Ok(names)
    }
}

impl PlayTarget for Replay {
    fn describe(&self) -> Result<TargetInfo, ProviderError> {
        Ok(TargetInfo {
            id: ID.to_string(),
            title: "Replay on an interface".to_string(),
            mode: names::mode::REPLAY.to_string(),
            runs_in: names::runs_in::HELPER.to_string(),
            accepts: vec![Accepts {
                formats: vec![formats::PCAP.to_string(), formats::PCAPNG.to_string()],
                ..Accepts::default()
            }],
            output: None,
            needs: vec![needs::NET_RAW.to_string(), needs::PROCESS_SPAWN.to_string()],
            right: names::right::REPLAY.to_string(),
            privileged: true,
            options: Options::schema().ok(),
            platforms: vec!["linux".to_string()],
        })
    }

    fn destinations(&self) -> Result<Vec<Destination>, ProviderError> {
        Ok(self
            .interface_names()?
            .into_iter()
            .map(|name| {
                let mut detail = Map::new();
                detail.set("isolated", Value::from(self.isolated.contains(&name)));
                Destination {
                    id: name.clone(),
                    name,
                    kind: names::destination::INTERFACE.to_string(),
                    detail,
                }
            })
            .collect())
    }

    fn fit(&self, item: &Map, destination: &str) -> Result<Fit, ProviderError> {
        let record = ItemRecord::from_map(item).map_err(|e| error::bad_value(&format!("{e:?}")))?;
        if !self.interface_names()?.iter().any(|n| n == destination) {
            return Ok(Fit {
                reason: Some(format!("no interface '{destination}' on this node")),
                ..Fit::default()
            });
        }
        let format = record.format.as_deref().unwrap_or("");
        let direct = [formats::PCAP, formats::PCAPNG]
            .iter()
            .any(|f| formats::matches(f, format));
        Ok(Fit {
            direct,
            needs_format: (!direct).then(|| formats::PCAP.to_string()),
            reason: (!direct).then(|| "only captures replay".to_string()),
        })
    }

    fn open(
        &self,
        request: PlayRequest,
        events: Object<dyn PlayEvents>,
    ) -> Result<Object<dyn PlaySession>, ProviderError> {
        let options = Options::from_value(&Value::from(request.options.clone()))
            .map_err(|e| error::bad_value(&format!("the replay's options: {e:?}")))?;
        let timing = Timing::parse(options.timing.as_deref().unwrap_or("original"))?;
        let interface = request.destination;
        if !self.interface_names()?.contains(&interface) {
            return Err(error::not_found(&format!(
                "no interface '{interface}' on this node"
            )));
        }
        match options.profile.as_deref().unwrap_or(profile::ISOLATED) {
            profile::ANY => {}
            profile::ISOLATED if self.isolated.contains(&interface) => {}
            profile::ISOLATED => {
                return Err(error::refused(&format!(
                    "'{interface}' is not marked isolated, and the profile '{}' sends only on isolated interfaces",
                    profile::ISOLATED
                )));
            }
            other => return Err(error::bad_value(&format!("no replay profile '{other}'"))),
        }
        let mut child = Command::new(&self.helper)
            .args(["--interface", &interface, "--timing", &timing.to_string()])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| {
                error::internal(&format!(
                    "the helper {} did not start: {e}",
                    self.helper.display()
                ))
            })?;
        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| error::internal("the helper has no standard input"))?;
        let shared = Arc::new(Mutex::new(Shared {
            state: SessionState::new(names::state::STARTING),
            child: Some(child),
        }));
        let feeder = Arc::clone(&shared);
        let url = request.input.url;
        std::thread::Builder::new()
            .name("areyto-replay-feed".to_string())
            .spawn(move || feed(&url, stdin, &feeder, events))
            .map_err(|e| error::internal(&format!("the replay could not start: {e}")))?;
        Ok(ReplaySession { shared }.into_object())
    }
}

struct Shared {
    state: SessionState,
    child: Option<Child>,
}

fn set(shared: &Mutex<Shared>, state: &str, reason: Option<String>) -> SessionState {
    let mut shared = shared
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    // A cancelled session stays cancelled whatever the feeder sees next.
    if shared.state.state != names::state::ENDED && shared.state.state != names::state::FAILED {
        shared.state.state = state.to_string();
        shared.state.reason = reason;
    }
    shared.state.clone()
}

/// Reads the capture from `url`, writes its frames to the helper, and waits for it.
fn feed(
    url: &str,
    mut stdin: impl Write,
    shared: &Mutex<Shared>,
    mut events: Object<dyn PlayEvents>,
) {
    let _ = events.state_changed(set(shared, names::state::PLAYING, None));
    let mut sent: u64 = 0;
    let mut broken = None;
    let walked = areyto_kit::fetch::open(url, None)
        .map_err(|e| e.to_string())
        .and_then(|input| {
            capture::frames(input, |frame| {
                let at = frame.at.map_or(0, |(s, ns)| wire::nanos(s, ns));
                match wire::write(&mut stdin, at, frame.data) {
                    Ok(()) => {
                        sent += 1;
                        true
                    }
                    Err(e) => {
                        broken = Some(format!("the helper stopped reading: {e}"));
                        false
                    }
                }
            })
            .map_err(|stop| format!("the capture could not be read: {stop:?}"))
        });
    drop(stdin);
    let child = shared
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .child
        .take();
    let output = child.map(Child::wait_with_output);
    let failure = match (walked, broken, output) {
        (Err(e), _, _) | (Ok(_), Some(e), _) => Some(e),
        (Ok(_), None, Some(Ok(out))) if !out.status.success() => Some(format!(
            "the helper failed ({}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        )),
        (Ok(_), None, Some(Err(e))) => Some(format!("the helper could not be waited for: {e}")),
        _ => None,
    };
    let _ = events.progress(sent, sent);
    match failure {
        Some(reason) => {
            let state = set(shared, names::state::FAILED, Some(reason.clone()));
            let _ = events.state_changed(state);
            let _ = events.failed(&reason);
        }
        None => {
            let state = set(shared, names::state::ENDED, None);
            let _ = events.state_changed(state);
            let _ = events.ended();
        }
    }
}

/// A replay in progress.
pub struct ReplaySession {
    shared: Arc<Mutex<Shared>>,
}

impl core::fmt::Debug for ReplaySession {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("ReplaySession").finish_non_exhaustive()
    }
}

impl PlaySession for ReplaySession {
    fn state(&mut self) -> Result<SessionState, ProviderError> {
        Ok(self
            .shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .state
            .clone())
    }

    /// `cancel` stops the helper: what it has sent stays sent.
    fn command(&mut self, command: PlayCommand) -> Result<(), ProviderError> {
        if command.name != names::command::CANCEL {
            return Err(error::unsupported(&format!(
                "a replay takes only '{}'",
                names::command::CANCEL
            )));
        }
        let mut shared = self
            .shared
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(child) = shared.child.as_mut() {
            let _ = child.kill();
        }
        shared.state.state = names::state::ENDED.to_string();
        shared.state.reason = Some("cancelled".to_string());
        Ok(())
    }
}

/// The README's examples, compiled and run as doctests so they stay true.
#[cfg(doctest)]
#[doc = include_str!("../README.md")]
struct ReadmeDoctests;
