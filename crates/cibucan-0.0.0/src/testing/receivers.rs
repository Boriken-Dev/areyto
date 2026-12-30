//! A controlled receiver and the contract common to receiver providers.

use alloc::collections::BTreeSet;
use alloc::string::{String, ToString};
use alloc::sync::{Arc, Weak};
use alloc::vec::Vec;
use std::sync::{Mutex, PoisonError};

use guatiao::library::{Object, ProviderError};

use crate::error;
use crate::model::Range;
use crate::receivers::{
    Action, Command, Failure, FailureCause, Found, FoundEvents, FoundWatch, Media, Phase, Playing,
    Receiver, Receivers, ReceiversInfo, Remote, RemoteEvents, RemoteState, RemoteTrack,
};

type Sink<T> = Mutex<Option<Object<T>>>;

fn lock<T>(value: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    value.lock().unwrap_or_else(PoisonError::into_inner)
}

fn notify<T: ?Sized + guatiao::library::Kind, V: Clone>(
    sinks: Vec<Arc<Sink<T>>>,
    value: V,
    mut call: impl FnMut(&mut Object<T>, V),
) {
    for sink in sinks {
        if let Some(events) = lock(&sink).as_mut() {
            call(events, value.clone());
        }
    }
}

fn listeners<T: ?Sized + guatiao::library::Kind>(
    sinks: &mut Vec<Weak<Sink<T>>>,
) -> Vec<Arc<Sink<T>>> {
    let active = sinks.iter().filter_map(Weak::upgrade).collect();
    sinks.retain(|sink| sink.strong_count() != 0);
    active
}

/// One receiver with no network or background threads. The test advances its clock.
#[derive(Clone)]
pub struct MockReceivers(Arc<Mutex<Device>>);

impl core::fmt::Debug for MockReceivers {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("MockReceivers").finish_non_exhaustive()
    }
}

struct Device {
    receiver: Receiver,
    state: RemoteState,
    found: Vec<Weak<Sink<dyn FoundEvents>>>,
    remotes: Vec<Weak<Sink<dyn RemoteEvents>>>,
    now: u64,
    started: bool,
    refused: BTreeSet<String>,
    link: Link,
    end: Option<u64>,
    next: Option<Media>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Link {
    Here,
    Away,
    Gone,
}

impl MockReceivers {
    /// Makes a receiver present at the given clock reading.
    pub fn new(receiver: Receiver, now_unix_ms: u64) -> Self {
        Self(Arc::new(Mutex::new(Device {
            receiver,
            state: RemoteState {
                volume: Some(1000),
                muted: Some(false),
                can: alloc::vec![Action::Volume, Action::Mute],
                ..RemoteState::default()
            },
            found: Vec::new(),
            remotes: Vec::new(),
            now: now_unix_ms,
            started: false,
            refused: BTreeSet::new(),
            link: Link::Here,
            end: None,
            next: None,
        })))
    }

    /// Refuses future loads of this format.
    pub fn refuse(&self, format: &str) {
        lock(&self.0).refused.insert(format.to_string());
    }

    /// Says what somebody else uses the device for, or that nobody does.
    pub fn busy_with(&self, what: Option<&str>) {
        let mut device = lock(&self.0);
        device.receiver.busy_with = what.map(ToString::to_string);
        if device.link != Link::Here {
            return;
        }
        let found = device.snapshot();
        let watchers = listeners(&mut device.found);
        drop(device);
        notify(watchers, found, |events, found| {
            let _ = events.changed(found);
        });
    }

    /// Replaces the state as if another controller changed it.
    pub fn by_others(&self, mut state: RemoteState) {
        self.change(|device| {
            state.by_others = true;
            device.state = state;
            device.end = device.state.length_ms;
            device.next = None;
        });
    }

    /// Says what can be gone to of the live item playing, and whether its beginning moves on with its end.
    /// [`advance`](Self::advance) then moves it.
    pub fn live(&self, range: Option<Range>, moves: Option<bool>) {
        self.change(|device| {
            device.state.live_range = range;
            device.state.live_moves = moves;
        });
    }

    /// Advances the clock, taking the next item at the end when one was queued.
    pub fn advance(&self, ms: u64) {
        self.change(|device| {
            device.now = device.now.saturating_add(ms);
            let moves = device.state.live_moves == Some(true);
            if let Some(range) = device.state.live_range.as_mut() {
                range.end = range.end.map(|end| end.saturating_add(ms));
                if moves {
                    range.start = range.start.saturating_add(ms);
                }
            }
            if device.state.phase == Phase::Playing
                && let Some(at) = device.state.at_ms
            {
                let step = ms.saturating_mul(u64::from(device.state.speed.unwrap_or(1000))) / 1000;
                let at = at.saturating_add(step);
                if let Some(shown) = device.state.shown_unix_ms.as_mut() {
                    *shown = shown.saturating_add(step);
                }
                if let Some(end) = device.end
                    && at >= end
                {
                    if let Some(next) = device.next.take() {
                        device.play(next);
                        // A paused item waits at its start.
                        if device.state.phase == Phase::Playing
                            && let Some(start) = device.state.at_ms
                        {
                            let position = start.saturating_add(at - end);
                            if let Some(end) = device.end
                                && position >= end
                            {
                                device.position(end);
                                device.state.phase = Phase::Ended;
                            } else {
                                device.position(position);
                            }
                        }
                    } else {
                        device.position(end);
                        device.state.phase = Phase::Ended;
                    }
                } else {
                    device.position(at);
                }
            }
        });
    }

    /// Makes the device stop answering.
    pub fn away(&self) {
        self.link(Link::Away);
    }

    /// Makes an away device answer again.
    pub fn back(&self) {
        self.link(Link::Here);
    }

    /// Removes the device and ends its sessions.
    pub fn vanish(&self) {
        self.link(Link::Gone);
    }

    fn link(&self, link: Link) {
        let mut device = lock(&self.0);
        if device.link == link || device.link == Link::Gone {
            return;
        }
        device.link = link;
        let found = device.snapshot();
        let state = device.state.clone();
        let watchers = listeners(&mut device.found);
        let remotes = listeners(&mut device.remotes);
        drop(device);
        notify(watchers, found, |events, found| {
            let _ = events.changed(found);
        });
        if link == Link::Gone {
            for sink in remotes {
                let events = lock(&sink).take();
                if let Some(mut events) = events {
                    events.gone("the device disappeared");
                }
            }
        } else {
            notify(remotes, state, |events, state| {
                if link == Link::Here {
                    let _ = events.back(state);
                } else {
                    events.away("the device is away");
                }
            });
        }
    }

    fn change(&self, change: impl FnOnce(&mut Device)) {
        let mut device = lock(&self.0);
        change(&mut device);
        if device.link != Link::Here {
            return;
        }
        let state = device.state.clone();
        let remotes = listeners(&mut device.remotes);
        drop(device);
        notify(remotes, state, |events, state| {
            let _ = events.changed(state);
        });
    }
}

impl Device {
    fn snapshot(&self) -> Found {
        Found {
            receivers: if self.started && self.link == Link::Here {
                alloc::vec![self.receiver.clone()]
            } else {
                Vec::new()
            },
            looking: self.started,
            why: None,
        }
    }

    fn position(&mut self, at: u64) {
        self.state.at_ms = Some(at);
        self.state.at_unix_ms = Some(self.now);
    }

    fn play(&mut self, media: Media) {
        self.end = media
            .range
            .as_ref()
            .and_then(|range| range.end)
            .or(media.length_ms);
        if media.length_ms.is_some() || media.range.is_some() || media.live {
            self.position(media.range.as_ref().map_or(0, |range| range.start));
        } else {
            self.state.at_ms = None;
            self.state.at_unix_ms = None;
        }
        self.state.phase = if media.paused {
            Phase::Paused
        } else {
            Phase::Playing
        };
        self.state.live_range = None;
        self.state.live_moves = None;
        self.state.behind_ms = media.start_behind_ms;
        self.state.shown_unix_ms = media.start_unix_ms;
        self.state.length_ms = media.length_ms;
        self.state.media = Some(Playing {
            id: media.id,
            title: media.title,
            format: Some(media.format),
            live: media.live,
        });
        self.state.by_others = false;
        self.state.failed = None;
        self.state.speed = Some(1000);
        self.state.can = alloc::vec![
            Action::Play,
            Action::Pause,
            Action::Volume,
            Action::Mute,
            Action::Stop
        ];
        // A live item is not sought here; `by_others` sets whatever else a test needs.
        if self.state.at_ms.is_some() && !media.live {
            self.state.can.push(Action::Seek);
        }
        self.state.tracks = media
            .tracks
            .into_iter()
            .enumerate()
            .map(|(index, track)| RemoteTrack {
                id: index.to_string(),
                kind: track.kind,
                language: track.language,
                title: track.title,
                chosen: false,
            })
            .collect();
        if !self.state.tracks.is_empty() {
            self.state.can.push(Action::Track);
        }
    }
}

impl Receivers for MockReceivers {
    fn describe(&self) -> Result<ReceiversInfo, ProviderError> {
        Ok(ReceiversInfo {
            id: "mock".into(),
            title: "Mock".into(),
            options: None,
        })
    }

    fn found(&self) -> Result<Found, ProviderError> {
        let mut device = lock(&self.0);
        device.started = true;
        Ok(device.snapshot())
    }

    fn watch(
        &self,
        events: Object<dyn FoundEvents>,
    ) -> Result<Object<dyn FoundWatch>, ProviderError> {
        let sink = Arc::new(Mutex::new(Some(events)));
        lock(&self.0).found.push(Arc::downgrade(&sink));
        Ok(Watch(Some(sink)).into_object())
    }

    fn add(&self, address: &str) -> Result<Receiver, ProviderError> {
        let device = lock(&self.0);
        if device.link == Link::Here && device.receiver.addresses.iter().any(|item| item == address)
        {
            Ok(device.receiver.clone())
        } else {
            Err(error::not_found("no device at that address"))
        }
    }

    fn open(
        &self,
        id: &str,
        events: Object<dyn RemoteEvents>,
    ) -> Result<Object<dyn Remote>, ProviderError> {
        let mut device = lock(&self.0);
        if device.link != Link::Here || device.receiver.id != id {
            return Err(error::not_found("no receiver with that id"));
        }
        let sink = Arc::new(Mutex::new(Some(events)));
        device.remotes.push(Arc::downgrade(&sink));
        Ok(Session {
            mock: self.clone(),
            sink: Some(sink),
        }
        .into_object())
    }
}

struct Watch(Option<Arc<Sink<dyn FoundEvents>>>);

impl FoundWatch for Watch {
    fn leave(&mut self) {
        if let Some(sink) = self.0.take() {
            lock(&sink).take();
        }
    }
}

struct Session {
    mock: MockReceivers,
    sink: Option<Arc<Sink<dyn RemoteEvents>>>,
}

impl Session {
    fn device(&self) -> Result<std::sync::MutexGuard<'_, Device>, ProviderError> {
        let device = lock(&self.mock.0);
        if self.sink.is_none() || device.link == Link::Gone {
            return Err(error::gone("the session ended"));
        }
        if device.link == Link::Away {
            return Err(error::busy("the device is away"));
        }
        Ok(device)
    }

    fn changed(&self, mut device: std::sync::MutexGuard<'_, Device>) {
        let state = device.state.clone();
        let remotes = listeners(&mut device.remotes);
        drop(device);
        notify(remotes, state, |events, state| {
            let _ = events.changed(state);
        });
    }
}

impl Remote for Session {
    fn load(&mut self, media: Media) -> Result<(), ProviderError> {
        media.validate()?;
        let mut device = self.device()?;
        if device.refused.contains(&media.format) {
            device.state.phase = Phase::Failed;
            device.state.failed = Some(Failure {
                why: FailureCause::Format,
                reason: "format refused".into(),
                format: Some(media.format),
            });
            self.changed(device);
            return Err(error::unsupported("format refused"));
        }
        device.next = None;
        device.play(media);
        self.changed(device);
        Ok(())
    }

    fn next(&mut self, media: Media) -> Result<(), ProviderError> {
        media.validate()?;
        let mut device = self.device()?;
        if device.refused.contains(&media.format) {
            return Err(error::unsupported("format refused"));
        }
        if !matches!(device.state.phase, Phase::Playing | Phase::Paused) {
            return Err(error::unsupported("no item to follow"));
        }
        device.next = Some(media);
        Ok(())
    }

    fn command(&mut self, command: Command) -> Result<(), ProviderError> {
        let mut device = self.device()?;
        if !device.state.can.contains(&command.action()) {
            return Err(error::unsupported("the command is unavailable"));
        }
        match command {
            Command::Play => device.state.phase = Phase::Playing,
            Command::Pause => device.state.phase = Phase::Paused,
            Command::Seek { ms } => device.position(ms),
            Command::Volume { level } if level <= 1000 => device.state.volume = Some(level),
            Command::Volume { .. } => {
                return Err(error::bad_value("volume must be in 0 through 1000"));
            }
            Command::Mute { muted } => device.state.muted = Some(muted),
            Command::Track { kind, id } => {
                if id.as_ref().is_some_and(|id| {
                    !device
                        .state
                        .tracks
                        .iter()
                        .any(|track| &track.id == id && track.kind == kind)
                }) {
                    return Err(error::not_found("no such track"));
                }
                for track in device
                    .state
                    .tracks
                    .iter_mut()
                    .filter(|track| track.kind == kind)
                {
                    track.chosen = Some(&track.id) == id.as_ref();
                }
            }
            Command::LiveEdge => {
                let end = device
                    .state
                    .live_range
                    .as_ref()
                    .and_then(|range| range.end)
                    .ok_or_else(|| error::unsupported("the live edge is unknown"))?;
                device.position(end);
            }
            Command::Stop => {
                device.state = RemoteState {
                    volume: device.state.volume,
                    muted: device.state.muted,
                    can: alloc::vec![Action::Volume, Action::Mute],
                    ..RemoteState::default()
                };
                device.next = None;
            }
        }
        device.state.by_others = false;
        self.changed(device);
        Ok(())
    }

    fn state(&mut self) -> Result<RemoteState, ProviderError> {
        Ok(self.device()?.state.clone())
    }

    fn leave(&mut self, stop: bool) -> Result<(), ProviderError> {
        let result = if stop && self.sink.is_some() {
            // Nothing to stop is not a failure.
            let playing = self
                .device()
                .map(|device| device.state.can.contains(&Action::Stop));
            playing.and_then(|playing| {
                if playing {
                    self.command(Command::Stop)
                } else {
                    Ok(())
                }
            })
        } else {
            Ok(())
        };
        if let Some(sink) = self.sink.take() {
            lock(&sink).take();
        }
        result
    }
}

#[derive(Clone)]
struct Events(Arc<Mutex<Vec<RemoteState>>>);

impl RemoteEvents for Events {
    fn changed(&mut self, state: RemoteState) -> Result<(), ProviderError> {
        lock(&self.0).push(state);
        Ok(())
    }
    fn away(&mut self, _: &str) {}
    fn back(&mut self, state: RemoteState) -> Result<(), ProviderError> {
        self.changed(state)
    }
    fn gone(&mut self, _: &str) {}
}

/// Tests a prepared receiver across the object boundary. It must begin idle and accept the given item, whose `id`
/// and `paused` the suite sets. A second session is the other controller. `wait` allows a scripted device to
/// deliver status before each observation.
pub fn suite(provider: &dyn Receivers, receiver: &str, media: Media, wait: impl Fn()) {
    assert!(!provider.describe().expect("provider").id.is_empty());
    let seen = Arc::new(Mutex::new(Vec::new()));
    let open = || {
        provider
            .open(receiver, Events(Arc::clone(&seen)).into_object())
            .expect("open")
    };
    let mut remote = open();
    wait();
    assert_eq!(remote.state().expect("state").phase, Phase::Idle);
    remote.load(media.clone()).expect("load");
    wait();
    assert_eq!(remote.state().expect("state").phase, Phase::Playing);
    assert!(
        lock(&seen)
            .iter()
            .any(|state| state.phase == Phase::Playing)
    );
    remote.leave(false).expect("leave");
    assert!(remote.state().is_err());
    let mut remote = open();
    wait();
    assert_eq!(remote.state().expect("state").phase, Phase::Playing);
    remote.leave(true).expect("stop and leave");
    let mut remote = open();
    wait();
    assert_eq!(remote.state().expect("state").phase, Phase::Idle);

    let name = |state: RemoteState| state.media.and_then(|playing| playing.id);
    let mut named = media.clone();
    named.id = Some("item-one".into());
    named.paused = true;
    remote.load(named).expect("load paused");
    wait();
    let state = remote.state().expect("state");
    assert!(matches!(state.phase, Phase::Paused | Phase::Playing));
    let paused = state.phase == Phase::Paused;
    assert_eq!(name(state).as_deref(), Some("item-one"));
    if paused {
        remote.command(Command::Play).expect("play");
        wait();
        let state = remote.state().expect("state");
        assert_eq!(state.phase, Phase::Playing);
        assert_eq!(name(state).as_deref(), Some("item-one"));
    }
    let mut other = open();
    let mut theirs = media;
    theirs.id = None;
    theirs.paused = false;
    other.load(theirs).expect("another controller loads");
    wait();
    assert_eq!(name(remote.state().expect("state")), None);
    other.leave(false).expect("leave");
    remote.leave(true).expect("stop and leave");
}

#[cfg(test)]
mod tests {
    use super::*;

    struct FoundLog(Arc<Mutex<Vec<Found>>>);

    impl FoundEvents for FoundLog {
        fn changed(&mut self, found: Found) -> Result<(), ProviderError> {
            lock(&self.0).push(found);
            Ok(())
        }
    }

    #[test]
    fn discovery_and_another_controller() {
        let mock = MockReceivers::new(
            Receiver {
                id: "one".into(),
                addresses: alloc::vec!["example.test".into()],
                ..Receiver::default()
            },
            0,
        );
        assert_eq!(mock.add("example.test").expect("added").id, "one");
        assert!(mock.found().expect("found").looking);
        let seen = Arc::new(Mutex::new(Vec::new()));
        let mut watch = mock
            .watch(FoundLog(Arc::clone(&seen)).into_object())
            .expect("watch");
        let mut remote = mock
            .open("one", Events(Arc::default()).into_object())
            .expect("open");
        mock.by_others(RemoteState {
            phase: Phase::Paused,
            at_ms: Some(25),
            ..RemoteState::default()
        });
        assert!(remote.state().expect("state").by_others);
        mock.away();
        mock.back();
        assert_eq!(lock(&seen)[0].receivers.len(), 0);
        assert_eq!(lock(&seen)[1].receivers[0].id, "one");
        mock.busy_with(Some("another controller"));
        assert_eq!(
            lock(&seen)[2].receivers[0].busy_with.as_deref(),
            Some("another controller")
        );
        watch.leave();
        mock.vanish();
        assert_eq!(lock(&seen).len(), 3);
    }

    #[test]
    fn a_live_item_is_handed_over_and_checked() {
        let mock = MockReceivers::new(
            Receiver {
                id: "one".into(),
                ..Receiver::default()
            },
            0,
        );
        let mut remote = mock
            .open("one", Events(Arc::default()).into_object())
            .expect("open");
        let range = |start, end| crate::model::Range {
            axis: crate::model::axis::TIME.into(),
            start,
            end,
        };
        let media = Media {
            format: "example/test".into(),
            live: true,
            start_unix_ms: Some(5000),
            range: Some(range(0, Some(9000))),
            ..Media::default()
        };
        remote.load(media.clone()).expect("an end beside a start");
        mock.advance(250);
        let state = remote.state().expect("state");
        assert_eq!(state.shown_unix_ms, Some(5250));
        assert!(!state.can.contains(&Action::Seek));
        let two = Media {
            range: Some(range(1, None)),
            ..media.clone()
        };
        assert!(remote.load(two).is_err());
        let not_time = Media {
            range: Some(crate::model::Range {
                axis: crate::model::axis::BYTES.into(),
                ..range(0, None)
            }),
            ..media
        };
        assert!(remote.load(not_time).is_err());
    }

    #[test]
    fn a_queued_item_has_its_name_and_a_live_window_moves_or_grows() {
        let mock = MockReceivers::new(
            Receiver {
                id: "one".into(),
                ..Receiver::default()
            },
            0,
        );
        let mut remote = mock
            .open("one", Events(Arc::default()).into_object())
            .expect("open");
        let item = |id: &str, paused| Media {
            format: "example/test".into(),
            length_ms: Some(1000),
            id: Some(id.into()),
            paused,
            ..Media::default()
        };
        remote.load(item("a", false)).expect("load");
        remote.next(item("b", true)).expect("queued");
        mock.advance(1500);
        let state = remote.state().expect("state");
        assert_eq!((state.phase, state.at_ms), (Phase::Paused, Some(0)));
        assert_eq!(state.media.and_then(|m| m.id).as_deref(), Some("b"));

        let window = || {
            Some(Range {
                axis: crate::model::axis::TIME.into(),
                start: 0,
                end: Some(1000),
            })
        };
        for (moves, start) in [(true, 500), (false, 0)] {
            mock.live(window(), Some(moves));
            mock.advance(500);
            let state = remote.state().expect("state");
            assert_eq!(state.live_moves, Some(moves));
            let range = state.live_range.expect("a window");
            assert_eq!((range.start, range.end), (start, Some(1500)));
        }
    }

    #[test]
    fn contract_and_clock() {
        let mock = MockReceivers::new(
            Receiver {
                id: "one".into(),
                ..Receiver::default()
            },
            1000,
        );
        let media = Media {
            address: "https://203.0.113.1/test?ticket=secret".into(),
            format: "example/test".into(),
            length_ms: Some(6000),
            ..Media::default()
        };
        suite(&mock, "one", media.clone(), || {});
        assert!(!alloc::format!("{media:?}").contains("secret"));
        let mut idle = mock
            .open("one", Events(Arc::default()).into_object())
            .expect("open");
        idle.leave(true).expect("nothing to stop");
        let mut remote = mock
            .open("one", Events(Arc::default()).into_object())
            .expect("open");
        remote.load(media.clone()).expect("load");
        mock.advance(1500);
        assert_eq!(remote.state().expect("state").at_ms, Some(1500));
        assert_eq!(remote.state().expect("state").at_unix_ms, Some(2500));
        mock.away();
        mock.advance(1500);
        mock.back();
        assert_eq!(remote.state().expect("state").at_ms, Some(3000));
        mock.refuse("example/test");
        assert!(remote.load(media).is_err());
        assert_eq!(
            remote.state().expect("state").failed.unwrap().why,
            FailureCause::Format
        );
        mock.vanish();
        assert!(remote.state().is_err());
        assert!(mock.found().expect("found").receivers.is_empty());
    }
}
