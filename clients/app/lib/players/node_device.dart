import 'dart:async';

import 'package:caney_player/caney_player.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../views/failed.dart';

/// What the node calls each kind of track.
const Map<String, TrackKind> _kinds = {
  'sound': TrackKind.sound,
  'text': TrackKind.subtitles,
  'picture': TrackKind.picture,
};

/// What each command of a session's `can` lets a person do.
const Map<String, PlayerAction> _actions = {
  'play': PlayerAction.play,
  'pause': PlayerAction.pause,
  'seek': PlayerAction.seek,
  'go_live': PlayerAction.toNewest,
  'volume': PlayerAction.volume,
  'mute': PlayerAction.mute,
  'track': PlayerAction.track,
};

/// One device of the node's while it is held: what is asked of it made calls on the node, and the node's sessions made
/// its states.
class NodeDevice {
  NodeDevice({
    required this.api,
    required this.target,
    required this.destination,
    required this.ask,
    required void Function(NodeDevice device) released,
    TargetSession? held,
  }) : session = held?.session {
    _states.onCancel = () => released(this);
  }

  final AreytoApi api;
  final String target;
  final String destination;

  /// Asks the node at once how the sessions stand: a load or a command went out.
  final void Function() ask;

  /// The node's session while it has one: what [read] is to be told of.
  String? session;

  bool _stopped = false;

  /// Numbers the states, one for each answer, which come in the order asked.
  int _order = 0;

  final StreamController<ElsewhereState> _states = StreamController();

  late final ElsewherePlayer player = ElsewherePlayer(states: _states.stream, take: _take);

  /// Loads [item] on the device to stand paused at [place]; a live one at its newest.
  Future<ElsewhereLoad> load(String item, PlaybackPlace? place) async {
    _stopped = false;
    try {
      final made = await api.play(
        item,
        target: target,
        destination: destination,
        start: place == null || place.isLive ? null : place.position,
        paused: true,
      );
      // Called off while the node was at it.
      if (_stopped) {
        await _end(made);
        return const ElsewhereLoad.refused('stopped');
      }
      session = made;
      ask();
      return const ElsewhereLoad.taken();
    } on ApiRefusal catch (e) {
      return ElsewhereLoad.refused(_why(e));
    }
  }

  Future<String?> stop(String item) async {
    _stopped = true;
    final held = session;
    return held == null ? null : _end(held);
  }

  Future<String?> _end(String held) async {
    try {
      await api.stop(held);
    } on ApiRefusal catch (e) {
      // A session that is gone is stopped.
      if (e.status != 404) return _why(e);
    }
    return null;
  }

  /// The node's own reason where it refused what was asked.
  String _why(ApiRefusal refusal) => switch (refusal.status) {
    400 || 409 || 502 => refusal.message,
    _ => failureWords(refusal),
  };

  /// What the node answered of [session]; null where it lists it no longer.
  void read(TargetSession? said) {
    if (_states.isClosed) return;
    if (said == null) {
      session = null;
      _states.add(const ElsewhereState.gone(''));
      return;
    }
    // The node forgets one that is over once it has said so.
    if (said.over) session = null;
    _states.add(_stateOf(said));
  }

  /// The node did not answer.
  void unanswered() {
    if (!_states.isClosed) _states.add(const ElsewhereState.away(null));
  }

  ElsewhereState _stateOf(TargetSession s) {
    final said = s.state;
    final order = ++_order;
    if (said == null) return ElsewhereState(phase: PlayerPhase.opening, item: s.item, order: order);
    if (said.away) return const ElsewhereState.away(null);
    final position = said.positionMs, length = said.durationMs, rate = said.rate;
    final back = said.live ? said.seekable : null;
    final behind = said.live ? said.behindMs : null;
    return ElsewhereState(
      phase: switch (said.state) {
        'idle' => PlayerPhase.idle,
        'starting' => PlayerPhase.opening,
        'playing' => PlayerPhase.playing,
        'paused' => PlayerPhase.paused,
        'ended' => PlayerPhase.ended,
        'failed' => PlayerPhase.failed,
        _ => PlayerPhase.waiting,
      },
      item: s.item,
      order: order,
      position: position == null ? null : Duration(milliseconds: position),
      age: s.age,
      length: length == null ? null : Duration(milliseconds: length),
      isLive: said.live,
      liveRange: back == null
          ? null
          : PlayerStretch(Duration(milliseconds: back.fromMs), Duration(milliseconds: back.toMs)),
      liveMoves: said.liveMoves ?? true,
      behind: behind == null ? null : Duration(milliseconds: behind),
      speed: rate != null && rate > 0 && rate.isFinite ? rate : 1,
      volume: ((said.volume ?? 1000) / 1000).clamp(0, 1).toDouble(),
      muted: said.muted,
      tracks: [
        for (final track in said.tracks)
          if (_kinds[track.kind] case final kind?)
            PlayerTrack(id: track.id, kind: kind, language: track.language, title: track.title, chosen: track.chosen),
      ],
      can: {
        for (final command in said.can) ?_actions[command],
        if (said.can.contains('track') && said.tracks.any((t) => _kinds[t.kind] == TrackKind.subtitles))
          PlayerAction.withoutSubtitles,
      },
      reason: said.reason,
    );
  }

  Future<bool> _take(ElsewhereCommand command) async {
    final held = session;
    final (String, Object?)? asked = switch (command) {
      ElsewherePlay() => ('play', null),
      ElsewherePause() => ('pause', null),
      ElsewhereSeek(:final to) => ('seek', to.inMilliseconds),
      ElsewhereNewest() => ('go_live', null),
      ElsewhereVolume(:final volume) => ('volume', (volume * 1000).round()),
      ElsewhereMute(:final muted) => ('mute', muted),
      ElsewhereTrack(:final kind, :final id) => (
        'track',
        {'kind': _kinds.entries.firstWhere((k) => k.value == kind).key, 'id': ?id},
      ),
      // The node has no such command.
      ElsewhereSpeed() || ElsewhereHold() => null,
    };
    if (held == null || asked == null) return false;
    try {
      await api.command(held, asked.$1, asked.$2);
      return true;
    } on ApiRefusal {
      return false;
    } finally {
      ask();
    }
  }
}
