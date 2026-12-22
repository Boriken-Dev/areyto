import 'package:flutter/widgets.dart';

/// The app's own controls over a player that plays by itself (the browser's media element): what it reports, and the
/// commands it was given ways to carry out.
class MediaControl extends ChangeNotifier {
  Duration _position = Duration.zero;
  Duration? _duration;
  bool _playing = false;
  VoidCallback? _play;
  VoidCallback? _pause;
  ValueChanged<Duration>? _seek;

  Duration get position => _position;
  Duration? get duration => _duration;
  bool get playing => _playing;

  /// Whether a player took this control: before one does, commands do nothing.
  bool get attached => _seek != null;

  /// A player takes this control, with how it plays, pauses and seeks.
  void attach({required VoidCallback play, required VoidCallback pause, required ValueChanged<Duration> seek}) {
    _play = play;
    _pause = pause;
    _seek = seek;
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
