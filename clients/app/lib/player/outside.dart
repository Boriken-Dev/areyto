import 'package:caney/playback.dart';
import 'package:caney_player/caney_player.dart';
import 'package:flutter/foundation.dart';

import 'desk.dart';

/// What the system does for a player: its media keys and what it shows of what plays, and a screen that stays on.
class PlayerSystem {
  const PlayerSystem();

  /// Keeps the screen on until what it gives is called.
  VoidCallback keepAwake(String why) => KeepAwake.hold(why: why).release;

  void show(PlayingInfo info, PlayingKeys keys) => NowPlaying.show(info, keys);

  void position({required Duration at, required Duration? length, required bool playing}) =>
      NowPlaying.position(at: at, length: length, playing: playing);

  void clear() => NowPlaying.clear();
}

/// How far the page's buttons and the system's keys skip.
const Duration skipsBack = Duration(seconds: 10);
const Duration skipsForward = Duration(seconds: 30);

/// Tells the system what the player at a [PlayerDesk] says, each thing only when it changed.
class PlayerOutside {
  PlayerOutside({required this.system, required this.desk});

  /// How far the place may be from where the system counts it to before it is told again.
  static const Duration _drift = Duration(seconds: 2);

  final PlayerSystem system;
  final PlayerDesk desk;

  VoidCallback? _release;
  (Object, bool)? _shown;
  ({Duration at, Duration? length, bool playing})? _told;
  final Stopwatch _since = Stopwatch();

  /// Says what plays: [opened] tells one opening of an item from another, [awake] whether the screen stays on.
  void tell({required Object opened, required PlayingInfo Function() info, required bool awake, required String why}) {
    if (awake) {
      _release ??= system.keepAwake(why);
    } else {
      _letSleep();
    }
    final controls = desk.controls;
    if (controls == null) return _clear();
    final length = desk.length;
    final seeks = controls.state.value.can.contains(PlayerAction.seek);
    if (_shown != (opened, seeks)) {
      _shown = (opened, seeks);
      _told = null;
      system.show(
        info(),
        PlayingKeys(
          play: desk.play,
          pause: desk.pause,
          skip: seeks ? (by) => desk.seek(desk.position + by) : null,
          skipBack: skipsBack,
          skipForward: skipsForward,
          seek: seeks ? desk.seek : null,
        ),
      );
    }
    final now = (at: desk.position, length: length, playing: desk.playing);
    if (_counted(now)) return;
    _told = now;
    _since
      ..reset()
      ..start();
    system.position(at: now.at, length: now.length, playing: now.playing);
  }

  /// Whether the system, counting on from what it was told last, is where [now] says.
  bool _counted(({Duration at, Duration? length, bool playing}) now) {
    final told = _told;
    if (told == null || told.length != now.length || told.playing != now.playing) return false;
    final counted = told.playing ? told.at + _since.elapsed : told.at;
    return (now.at - counted).abs() <= _drift;
  }

  void _letSleep() {
    _release?.call();
    _release = null;
  }

  void _clear() {
    if (_shown == null) return;
    _shown = null;
    _told = null;
    system.clear();
  }

  void dispose() {
    _letSleep();
    _clear();
  }
}
