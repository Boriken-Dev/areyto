import 'package:caney_player/caney_player.dart';
import 'package:flutter/widgets.dart';

import '../api/models.dart';

/// What can be picked of how an item plays, and what is picked: the player's menu shows it, and [onPick] plays it so.
class PlayOptions {
  const PlayOptions({
    required this.picked,
    required this.onPick,
    this.asItIs = false,
    this.sounds = const [],
    this.sizes = const [],
    this.heights = const [],
    this.note,
    this.coded,
  });

  final PlayPick picked;
  final ValueChanged<PlayPick> onPick;

  /// Whether what plays now is the item as it is.
  final bool asItIs;

  /// The item's sound tracks.
  final List<MediaTrack> sounds;

  /// The sizes the player moves between by itself, the smallest first; empty when it plays one.
  final List<PlaySize> sizes;

  /// Where it plays one, the sizes of picture it can be made smaller to, in lines.
  final List<int> heights;

  /// What is being converted and why, in a line; null when nothing is.
  final String? note;

  /// The size the item's own picture is coded in, when known; what plays may show it smaller or wider.
  final Size? coded;
}

/// How a person wants an item played.
class PlayPick {
  const PlayPick({this.original = false, this.sound, this.height, this.size});

  /// As it is, whatever the player says of it.
  final bool original;

  /// The sound track, by its place among the item's; the item's default when null.
  final int? sound;

  /// The most lines of picture; the item's own when null.
  final int? height;

  /// The size held, of those a player moves between; it moves by itself when null.
  final PlaySize? size;

  /// Whether how it plays is left to the player.
  bool get automatic => !original && height == null && size == null;
}

/// What the page's bars, keys, menu and overlay share with what plays the item open: its [PlayerControls] once a
/// player is made for it, and what the menu offers beyond them. It notifies when the player's state or place does.
class PlayerDesk extends ChangeNotifier {
  PlayerControls? _controls;
  VoidCallback? _hear;
  Duration? Function()? _now;

  /// The controls know no place or length while a way opens, and no new place until the next tick after a seek.
  Duration? _from, _length, _sought;

  bool _stopped = false;
  bool _gone = false;
  PlayOptions? _options;
  Size? _picture;

  /// What is drawn over the picture, in the space the picture is shown in; set before the player is made.
  WidgetBuilder? over;

  /// The player's controls; null before one is made, and once nothing plays.
  PlayerControls? get controls => _controls;

  /// Whether nothing plays, and what would says why in its place, with a button of its own.
  bool get stopped => _stopped;

  /// What can be picked of how it plays, once what plays it knows.
  PlayOptions? get options => _options;

  set options(PlayOptions? options) {
    _options = options;
    notifyListeners();
  }

  /// The size of the picture shown, in its own pixels, once known.
  Size? get picture => _picture;

  set picture(Size? size) {
    if (size == _picture) return;
    _picture = size;
    notifyListeners();
  }

  PlayerState? get state => _controls?.state.value;

  bool get _opening => state?.phase == PlayerPhase.opening;

  Duration get position => _sought ?? (_opening ? _from : null) ?? _controls?.position.value ?? Duration.zero;

  Duration? get length => state?.length ?? (_opening ? _length : null);

  bool get playing => switch (state?.phase) {
    PlayerPhase.playing || PlayerPhase.waiting => true,
    _ => false,
  };

  /// Where the player is at this instant, for what follows it more closely than [position] tells.
  Duration get now => _opening || _sought != null ? position : _now?.call() ?? position;

  /// The player made for the item open. [hear] gives back the sound a browser withheld, which [PlayerControls] cannot.
  void take(PlayerControls controls, {VoidCallback? hear, Duration? Function()? now}) {
    if (identical(controls, _controls)) return;
    _leave();
    _controls = controls;
    _hear = hear;
    _now = now;
    _stopped = false;
    controls.state.addListener(_told);
    controls.position.addListener(_moved);
    notifyListeners();
  }

  /// The next way opens from [from]: it is where the player is until it shows.
  void opening(Duration? from) {
    _from = from;
    _sought = null;
  }

  /// Nothing plays, and what would says why in its place.
  void stop() {
    _leave();
    _stopped = true;
    _picture = null;
    notifyListeners();
  }

  /// The player goes; told after the frame, since it goes while the page is being built or taken down.
  void drop(PlayerControls controls) {
    if (!identical(controls, _controls)) return;
    _leave();
    _picture = null;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!_gone) notifyListeners();
    });
  }

  void _leave() {
    _controls?.state.removeListener(_told);
    _controls?.position.removeListener(_moved);
    _controls = null;
    _hear = null;
    _now = null;
    _from = _length = _sought = null;
  }

  void _told() {
    _length = state?.length ?? _length;
    notifyListeners();
  }

  void _moved() {
    _sought = null;
    notifyListeners();
  }

  /// Call it in the press itself, where the browser gives the sound back.
  void play() {
    if (state?.silenced ?? false) _hear?.call();
    _controls?.play();
  }

  void pause() => _controls?.pause();

  void toggle() => playing ? pause() : play();

  void seek(Duration to) {
    final controls = _controls, end = length;
    if (controls == null) return;
    final at = to < Duration.zero ? Duration.zero : (end != null && to > end ? end : to);
    _sought = at;
    notifyListeners();
    controls.seek(at);
  }

  @override
  void dispose() {
    _leave();
    _gone = true;
    super.dispose();
  }
}

/// Hands a [PlayerDesk] to what plays under it, so the page's controls drive it.
class PlayerDeskScope extends InheritedWidget {
  const PlayerDeskScope({super.key, required this.desk, required super.child});

  final PlayerDesk desk;

  static PlayerDesk? maybeOf(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<PlayerDeskScope>()?.desk;

  @override
  bool updateShouldNotify(PlayerDeskScope old) => old.desk != desk;
}
