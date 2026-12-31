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
  PlayerControls? _away;
  bool _stopped = false;
  bool _gone = false;
  PlayOptions? _options;
  Size? _picture;

  /// What is drawn over the picture, in the space the picture is shown in; set before the player is made.
  WidgetBuilder? over;

  /// What the page drives: the device's controls while the item plays on one, else the player's; null before one is
  /// made, and once nothing plays.
  PlayerControls? get controls => _away ?? _controls;

  /// The controls of the device the item plays on; null while it does not.
  set away(PlayerControls? controls) {
    if (identical(controls, _away)) return;
    _away?.state.removeListener(notifyListeners);
    _away?.position.removeListener(notifyListeners);
    _away = controls;
    controls?.state.addListener(notifyListeners);
    controls?.position.addListener(notifyListeners);
    notifyListeners();
  }

  /// Whether nothing plays, and what would says why in its place, with a button of its own.
  bool get stopped => _away == null && _stopped;

  /// What can be picked of how it plays here, once what plays it knows.
  PlayOptions? get options => _away == null ? _options : null;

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

  PlayerState? get state => controls?.state.value;

  Duration get position => controls?.position.value ?? Duration.zero;

  Duration? get length => state?.length;

  bool get playing => switch (state?.phase) {
    PlayerPhase.playing || PlayerPhase.waiting => true,
    _ => false,
  };

  /// Where the player is at this instant, for what follows it more closely than [position] tells.
  Duration get now => controls?.positionNow ?? position;

  /// What plays the item open from now on.
  void take(PlayerControls controls) {
    if (identical(controls, _controls)) return;
    _leave();
    _controls = controls;
    _stopped = false;
    controls.state.addListener(notifyListeners);
    controls.position.addListener(notifyListeners);
    notifyListeners();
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
    _controls?.state.removeListener(notifyListeners);
    _controls?.position.removeListener(notifyListeners);
    _controls = null;
  }

  /// Call it in the press itself, where the browser gives the sound back.
  void play() {
    if (state?.silenced ?? false) controls?.hear();
    controls?.play();
  }

  void pause() => controls?.pause();

  void toggle() => playing ? pause() : play();

  void seek(Duration to) {
    final driven = controls, end = length;
    if (driven == null) return;
    driven.seek(to < Duration.zero ? Duration.zero : (end != null && to > end ? end : to));
  }

  @override
  void dispose() {
    _leave();
    _away?.state.removeListener(notifyListeners);
    _away?.position.removeListener(notifyListeners);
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
