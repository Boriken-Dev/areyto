import 'package:flutter/widgets.dart';

import '../api/models.dart';

/// What can be picked of how an item plays, and what is picked: the player's menu shows it, and [onPick] plays it so.
class PlayOptions {
  const PlayOptions({
    required this.picked,
    required this.onPick,
    this.asItIs = false,
    this.sounds = const [],
    this.heights = const [],
    this.note,
  });

  final PlayPick picked;
  final ValueChanged<PlayPick> onPick;

  /// Whether what plays now is the item as it is.
  final bool asItIs;

  /// The item's sound tracks.
  final List<MediaTrack> sounds;

  /// The sizes of picture it can be made smaller to, in lines.
  final List<int> heights;

  /// What is being converted and why, in a line; null when nothing is.
  final String? note;
}

/// How a person wants an item played.
class PlayPick {
  const PlayPick({this.original = false, this.sound, this.height});

  /// As it is, whatever the player says of it.
  final bool original;

  /// The sound track, by its place among the item's; the item's default when null.
  final int? sound;

  /// The most lines of picture; the item's own when null.
  final int? height;
}

/// The app's own controls over a player that plays by itself (the browser's media element): what it reports, and the
/// commands it was given ways to carry out.
class MediaControl extends ChangeNotifier {
  Duration _position = Duration.zero;
  Duration? _duration;
  bool _playing = false;
  VoidCallback? _play;
  VoidCallback? _pause;
  ValueChanged<Duration>? _seek;

  PlayOptions? _options;

  /// What can be picked of how it plays, once what plays it knows.
  PlayOptions? get options => _options;

  set options(PlayOptions? options) {
    _options = options;
    notifyListeners();
  }

  Duration get position => _position;
  Duration? get duration => _duration;
  bool get playing => _playing;

  /// Whether a player took this control: before one does, commands do nothing.
  bool get attached => _seek != null;

  bool _stopped = false;

  /// Whether nothing plays, and what would says why in its place, with a button of its own.
  bool get stopped => _stopped;

  /// No player drives this any more: none could play the item.
  void stop() {
    _play = _pause = null;
    _seek = null;
    _playing = false;
    _stopped = true;
    notifyListeners();
  }

  /// A player takes this control, with how it plays, pauses and seeks.
  void attach({required VoidCallback play, required VoidCallback pause, required ValueChanged<Duration> seek}) {
    _play = play;
    _pause = pause;
    _seek = seek;
    _stopped = false;
    notifyListeners();
  }

  /// What the player says of itself.
  void report({required Duration position, Duration? duration, required bool playing}) {
    if (position == _position && duration == _duration && playing == _playing) return;
    _position = position;
    _duration = duration ?? _duration;
    _playing = playing;
    notifyListeners();
  }

  void play() => _play?.call();

  void pause() => _pause?.call();

  void toggle() => _playing ? pause() : play();

  void seek(Duration to) {
    final length = _duration;
    final at = to < Duration.zero ? Duration.zero : (length != null && to > length ? length : to);
    _seek?.call(at);
    report(position: at, duration: length, playing: _playing);
  }
}

/// Hands a [MediaControl] to the player drawn under it, so the page's controls drive it instead of its own.
class MediaControlScope extends InheritedWidget {
  const MediaControlScope({super.key, required this.control, required super.child});

  final MediaControl control;

  static MediaControl? maybeOf(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<MediaControlScope>()?.control;

  @override
  bool updateShouldNotify(MediaControlScope old) => old.control != control;
}
