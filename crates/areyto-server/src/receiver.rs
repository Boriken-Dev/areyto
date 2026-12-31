//! Adapts a receiver provider to a node play target.

extern crate alloc;

use alloc::collections::VecDeque;
use alloc::sync::Arc;
use core::time::Duration;
use std::sync::{Mutex, OnceLock, mpsc};
use std::thread;

use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::guatiao::{FromValue, Map, ToValue, Value};
use areyto_api::kinds::play_target::{
    Command, Destination, Fit, PlayRequest, SessionState, TargetInfo,
};
use areyto_api::models::ItemRecord;
use areyto_api::names::{command, destination, mode, right, runs_in, state};
use areyto_api::{PlayEvents, PlaySession, PlayTarget, error, needs};
use cibucan::model::{Range, axis};
use cibucan::receivers::{
    Action, Command as RemoteCommand, FailureCause, Media, Phase, Receiver, Receivers, Remote,
    RemoteEvents, RemoteState,
};

use crate::output::lock;

pub(crate) struct Target {
    id: String,
    receivers: Arc<dyn Receivers>,
}

impl Target {
    pub(crate) fn new(id: &str, receivers: Arc<dyn Receivers>) -> Self {
        Self {
            id: id.to_string(),
            receivers,
        }
    }

    fn device(&self, id: &str) -> Result<Receiver, ProviderError> {
        self.receivers
            .found()?
            .receivers
            .into_iter()
            .find(|receiver| receiver.id == id)
            .ok_or_else(|| error::not_found("the receiver is not available"))
    }
}

impl PlayTarget for Target {
    fn describe(&self) -> Result<TargetInfo, ProviderError> {
        Ok(TargetInfo {
            id: self.id.clone(),
            title: self.receivers.describe()?.title,
            mode: mode::CAST.to_string(),
            runs_in: runs_in::SERVER.to_string(),
            needs: vec![needs::NET_CONNECT.to_string()],
            right: right::CAST.to_string(),
            ..TargetInfo::default()
        })
    }

    fn destinations(&self) -> Result<Vec<Destination>, ProviderError> {
        self.receivers
            .found()?
            .receivers
            .into_iter()
            .map(|device| {
                let detail = device
                    .to_value()
                    .ok()
                    .and_then(|value| Map::try_from(value).ok())
                    .ok_or_else(|| error::bad_value("the receiver has invalid details"))?;
                Ok(Destination {
                    id: device.id,
                    name: device.name,
                    kind: destination::RECEIVER.to_string(),
                    detail,
                })
            })
            .collect()
    }

    fn fit(&self, item: &Map, id: &str) -> Result<Fit, ProviderError> {
        let device = self.device(id)?;
        let record =
            ItemRecord::from_map(item).map_err(|_| error::bad_value("invalid item record"))?;
        let live = record
            .shape
            .is_some_and(|shape| shape.temporality == areyto_api::shape::temporality::LIVE);
        let takes =
            areyto_kit::receiver::ask(device.takes.into_iter().filter(|take| !live || take.live));
        if takes.takes.is_empty() {
            return Ok(Fit {
                ask: None,
                reason: Some("the receiver declares no format it plays for this item".to_string()),
            });
        }
        Ok(Fit {
            ask: Some(takes),
            reason: None,
        })
    }

    fn open(
        &self,
        request: PlayRequest,
        events: Object<dyn PlayEvents>,
    ) -> Result<Object<dyn PlaySession>, ProviderError> {
        let context = request
            .remote
            .ok_or_else(|| error::bad_value("receiver playback needs a session id"))?;
        let (send, receive) = mpsc::channel();
        let media = Media {
            address: request.input.url,
            format: request.format,
            piece_format: context.piece_format,
            title: request.item.title,
            artwork: context.artwork.into_iter().map(|input| input.url).collect(),
            range: request.start.and_then(|start| start.ms).map(|start| Range {
                axis: axis::TIME.to_string(),
                start,
                end: None,
            }),
            live: context.live,
            paused: context.paused,
            length_ms: context.duration_ms,
            id: Some(context.id),
            ..Media::default()
        };
        let mut choices = VecDeque::from([media.clone()]);
        choices.extend(context.alternatives.into_iter().map(|choice| Media {
            address: choice.input.url,
            format: choice.format,
            piece_format: choice.piece_format,
            ..media.clone()
        }));
        let started = Arc::new(OnceLock::new());
        let starting = Arc::clone(&started);
        let receivers = Arc::clone(&self.receivers);
        let observe = Observe(send.clone()).into_object();
        let worker = thread::Builder::new()
            .spawn(move || {
                // A device that sleeps takes seconds to answer, so nobody waits for it but this thread.
                let begun = receivers.open(&request.destination, observe);
                let started = starting.get_or_init(|| start(begun, events, choices, media));
                let Ok(driver) = started else {
                    return;
                };
                // Position can change without an event. Poll even when the person has no session bar open.
                loop {
                    match receive.recv_timeout(Duration::from_secs(5)) {
                        Ok(Signal::Leave) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
                        Ok(Signal::Away) => lock(driver).away(),
                        Ok(Signal::Gone) => lock(driver).fail("the receiver went away"),
                        Ok(Signal::Changed) | Err(mpsc::RecvTimeoutError::Timeout) => {
                            lock(driver).refresh()
                        }
                    }
                    if lock(driver).terminal {
                        break;
                    }
                }
            })
            .map_err(|_| error::refused("the receiver could not be watched"))?;
        Ok(Session {
            started,
            send,
            worker: Some(worker),
        }
        .into_object())
    }
}

/// A session's driver once its device answered, or why it never did.
type Started = Result<Mutex<Driver>, &'static str>;

fn start(
    begun: Result<Object<dyn Remote>, ProviderError>,
    mut events: Object<dyn PlayEvents>,
    choices: VecDeque<Media>,
    current: Media,
) -> Started {
    let Ok(remote) = begun else {
        let reason = "the receiver could not be opened";
        let _ = events.state_changed(failed(reason));
        let _ = events.failed(reason);
        return Err(reason);
    };
    let mut driver = Driver {
        remote,
        events,
        choices,
        current,
        shown: SessionState::new(state::STARTING),
        terminal: false,
        owned: false,
        position: None,
    };
    if let Err(why) = driver.load() {
        driver.fail(&why.message);
    }
    Ok(Mutex::new(driver))
}

enum Signal {
    Changed,
    Away,
    Gone,
    Leave,
}

struct Observe(mpsc::Sender<Signal>);

impl RemoteEvents for Observe {
    fn changed(&mut self, _state: RemoteState) -> Result<(), ProviderError> {
        let _ = self.0.send(Signal::Changed);
        Ok(())
    }

    fn away(&mut self, _reason: &str) {
        let _ = self.0.send(Signal::Away);
    }

    fn back(&mut self, state: RemoteState) -> Result<(), ProviderError> {
        self.changed(state)
    }

    fn gone(&mut self, _reason: &str) {
        let _ = self.0.send(Signal::Gone);
    }
}

struct Driver {
    remote: Object<dyn Remote>,
    events: Object<dyn PlayEvents>,
    choices: VecDeque<Media>,
    current: Media,
    shown: SessionState,
    terminal: bool,
    owned: bool,
    position: Option<u64>,
}

impl Driver {
    fn owns(&self, state: &RemoteState) -> bool {
        state.media.as_ref().and_then(|media| media.id.as_ref()) == self.current.id.as_ref()
    }

    fn refused_format(&self, state: &RemoteState) -> bool {
        state.phase == Phase::Failed
            && state.failed.as_ref().is_some_and(|failure| {
                failure.why == FailureCause::Format
                    && failure.format.as_ref().is_none_or(|format| {
                        areyto_api::formats::matches(format, &self.current.format)
                    })
            })
    }

    fn load(&mut self) -> Result<(), ProviderError> {
        while let Some(media) = self.choices.pop_front() {
            self.current = media;
            self.owned = false;
            if self.remote.load(self.current.clone()).is_ok() {
                return Ok(());
            }
            if !self
                .remote
                .state()
                .is_ok_and(|state| self.refused_format(&state))
            {
                return Err(error::refused("the receiver could not load the item"));
            }
            self.retrying();
        }
        Err(error::refused("the receiver refused every offered format"))
    }

    fn show(&mut self, shown: SessionState) {
        if self.shown != shown {
            let _ = self.events.state_changed(shown.clone());
            self.shown = shown;
        }
    }

    fn retrying(&mut self) {
        if !self.choices.is_empty() {
            let mut shown = SessionState::new(state::STARTING);
            shown.reason =
                Some("the receiver refused the format; trying the next choice".to_string());
            self.show(shown);
        }
    }

    fn away(&mut self) {
        if !self.terminal {
            let mut shown = self.shown.clone();
            shown.can.clear();
            shown.away = true;
            shown.reason = Some("the receiver stopped answering".to_string());
            self.show(shown);
        }
    }

    fn fail(&mut self, reason: &str) {
        if !self.terminal {
            self.terminal = true;
            self.show(failed(reason));
            let _ = self.events.failed(reason);
        }
    }

    fn keep_position(&mut self, state: &RemoteState) {
        // One that loads is at 0, wherever it was asked to begin.
        if matches!(state.phase, Phase::Playing | Phase::Paused)
            && let Some(position) = state.at_ms
            && self.position != Some(position)
        {
            self.position = Some(position);
            let _ = self.events.progress(position, state.length_ms.unwrap_or(0));
        }
    }

    fn refresh(&mut self) {
        if self.terminal {
            return;
        }
        let Ok(remote) = self.remote.state() else {
            return;
        };
        let ours = self.owns(&remote);
        if self.refused_format(&remote) && (ours || (!remote.by_others && remote.media.is_none())) {
            self.retrying();
            if self.load().is_err() {
                self.fail("the receiver could not play any offered format");
            }
            return;
        }
        if !ours {
            if self.owned || remote.by_others {
                self.terminal = true;
                let mut shown = SessionState::new(state::ENDED);
                shown.reason = Some("this item is no longer playing on the receiver".to_string());
                self.show(shown);
            }
            return;
        }
        self.owned = true;
        match remote.phase {
            Phase::Failed => self.fail("the receiver could not play the item"),
            Phase::Ended => {
                self.terminal = true;
                self.show(session_state(&remote));
                let _ = self.events.ended();
            }
            _ => {
                self.keep_position(&remote);
                let mut shown = session_state(&remote);
                for track in &mut shown.tracks {
                    if track.id.contains(&self.current.address) {
                        track.id.clear();
                    }
                    if track.kind.contains(&self.current.address) {
                        track.kind.clear();
                    }
                    track.language = track
                        .language
                        .take()
                        .filter(|s| !s.contains(&self.current.address));
                    track.title = track
                        .title
                        .take()
                        .filter(|s| !s.contains(&self.current.address));
                }
                self.show(shown);
            }
        }
    }

    fn close(&mut self) -> Result<(), ProviderError> {
        let stop = self.remote.state().is_ok_and(|state| {
            if !self.owns(&state) {
                return false;
            }
            if !self.terminal {
                self.keep_position(&state);
            }
            !matches!(state.phase, Phase::Idle | Phase::Ended | Phase::Failed)
        });
        self.remote
            .leave(stop)
            .map_err(|_| error::refused("the receiver could not close the session"))?;
        self.terminal = true;
        self.show(SessionState::new(state::ENDED));
        Ok(())
    }
}

fn failed(reason: &str) -> SessionState {
    let mut shown = SessionState::new(state::FAILED);
    shown.reason = Some(reason.to_string());
    shown
}

fn action_name(action: &Action) -> Option<&str> {
    Some(match action {
        Action::Play => command::PLAY,
        Action::Pause => command::PAUSE,
        Action::Seek => command::SEEK,
        Action::LiveEdge => command::GO_LIVE,
        Action::Volume => command::VOLUME,
        Action::Mute => command::MUTE,
        Action::Track => command::TRACK,
        Action::Stop => command::STOP,
        _ => return None,
    })
}

fn session_state(remote: &RemoteState) -> SessionState {
    let phase = match remote.phase {
        Phase::Idle => "idle",
        Phase::Playing => state::PLAYING,
        Phase::Loading => state::STARTING,
        Phase::Waiting => "waiting",
        Phase::Paused => state::PAUSED,
        Phase::Ended => state::ENDED,
        Phase::Failed => state::FAILED,
        _ => "other",
    };
    SessionState {
        state: phase.to_string(),
        position_ms: remote.at_ms,
        position_unix_ms: remote.at_unix_ms,
        duration_ms: remote.length_ms,
        rate: remote.speed.map(|speed| f64::from(speed) / 1_000.0),
        volume: remote.volume,
        muted: remote.muted,
        seekable: remote
            .live_range
            .clone()
            .filter(|range| range.axis == axis::TIME)
            .or_else(|| {
                remote
                    .length_ms
                    .filter(|_| remote.can.contains(&Action::Seek))
                    .map(|end| Range {
                        axis: axis::TIME.to_string(),
                        start: 0,
                        end: Some(end),
                    })
            }),
        can: remote
            .can
            .iter()
            .filter_map(action_name)
            .map(str::to_string)
            .collect(),
        tracks: remote.tracks.clone(),
        live: remote.media.as_ref().is_some_and(|media| media.live),
        live_moves: remote.live_moves,
        behind_ms: remote.behind_ms,
        ..SessionState::default()
    }
}

#[derive(FromValue)]
#[map(crate = ::areyto_api::guatiao, deny_unknown_fields)]
struct Track {
    kind: String,
    id: Option<String>,
}

fn argument<T: FromValue>(value: Option<&Value>, expected: &str) -> Result<T, ProviderError> {
    value
        .and_then(|value| T::from_value(value).ok())
        .ok_or_else(|| error::bad_value(expected))
}

fn command_for(command: &Command) -> Result<RemoteCommand, ProviderError> {
    let value = command.value.as_ref();
    Ok(match command.name.as_str() {
        command::PLAY => RemoteCommand::Play,
        command::PAUSE => RemoteCommand::Pause,
        command::SEEK => RemoteCommand::Seek {
            ms: argument(value, "seek needs milliseconds")?,
        },
        command::GO_LIVE => RemoteCommand::LiveEdge,
        command::VOLUME => {
            let level = argument(value, "volume needs a level from 0 to 1000")?;
            if level > 1000 {
                return Err(error::bad_value("volume must be from 0 to 1000"));
            }
            RemoteCommand::Volume { level }
        }
        command::MUTE => RemoteCommand::Mute {
            muted: argument(value, "mute needs a boolean")?,
        },
        command::TRACK => {
            let Track { kind, id } = argument(value, "track needs a kind and an optional id")?;
            RemoteCommand::Track { kind, id }
        }
        command::STOP => RemoteCommand::Stop,
        _ => {
            return Err(error::unsupported(
                "the receiver does not support that command",
            ));
        }
    })
}

struct Session {
    /// Unset until the device answered.
    started: Arc<OnceLock<Started>>,
    send: mpsc::Sender<Signal>,
    worker: Option<thread::JoinHandle<()>>,
}

impl Drop for Session {
    fn drop(&mut self) {
        let _ = self.send.send(Signal::Leave);
        // A node shutdown releases the remote without stopping the device.
        if let Some(worker) = self.worker.take()
            && worker.thread().id() != thread::current().id()
        {
            let _ = worker.join();
        }
    }
}

impl PlaySession for Session {
    fn state(&mut self) -> Result<SessionState, ProviderError> {
        Ok(match self.started.get() {
            None => SessionState::new(state::STARTING),
            Some(Err(reason)) => failed(reason),
            Some(Ok(driver)) => {
                let mut driver = lock(driver);
                driver.refresh();
                driver.shown.clone()
            }
        })
    }

    fn command(&mut self, command: Command) -> Result<(), ProviderError> {
        if command.name == command::CANCEL {
            // What is still being loaded would play on after an answer given now.
            return match self.started.wait() {
                Ok(driver) => lock(driver).close(),
                Err(_) => Ok(()),
            };
        }
        let command = command_for(&command)?;
        let Some(Ok(driver)) = self.started.get() else {
            return Err(error::refused("the receiver cannot do that now"));
        };
        let mut driver = lock(driver);
        let remote = driver
            .remote
            .state()
            .map_err(|_| error::refused("the receiver is unavailable"))?;
        if driver.terminal || !driver.owns(&remote) || !remote.can.contains(&command.action()) {
            return Err(error::refused("the receiver cannot do that now"));
        }
        if matches!(command, RemoteCommand::Stop) {
            return driver.close();
        }
        driver
            .remote
            .command(command)
            .map_err(|_| error::refused("the receiver refused the command"))?;
        driver.refresh();
        Ok(())
    }
}
