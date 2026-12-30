import 'dart:async';

import '../api/api.dart';
import '../api/models.dart';

/// How far through a stream its end counts as reached.
const double finishedAt = 0.97;

/// An instant as RFC 3339 in UTC to the second, as the node keeps `last_played`.
String instantText(DateTime at) {
  final u = at.toUtc();
  String two(int n) => n.toString().padLeft(2, '0');
  return '${u.year.toString().padLeft(4, '0')}-${two(u.month)}-${two(u.day)}T${two(u.hour)}:${two(u.minute)}:${two(u.second)}Z';
}

final Expando<StreamController<(String, UserState)>> _places = Expando('places kept');

StreamController<(String, UserState)> _placesOf(AreytoApi api) => _places[api] ??= StreamController.broadcast();

/// Each place the node has kept from a player over [api], by item ref, as it was written: what shows an item shows
/// the person's place from it, with no reading that could come before the last write.
Stream<(String, UserState)> placesKept(AreytoApi api) => _placesOf(api).stream;

/// Keeps a person's place in an item on the node (`PUT /api/v1/items/{ref}/state`). A place is written once it has
/// settled for [settle], at most [every] apart while it keeps moving, and at once when play pauses, the page is
/// hidden or the player closes; each write sets `last_played`. Reaching the end ([finishedAt] of a stream's length,
/// or a sequence's last unit) raises `played` and clears the place. A place no different from the last one written is
/// not written again; the rest of the person's state is sent back as it was listed.
class ProgressKeeper {
  ProgressKeeper({
    required this.api,
    required this.item,
    this.every = const Duration(seconds: 30),
    this.settle = const Duration(seconds: 2),
    DateTime Function()? clock,
  }) : _state = item.state ?? const UserState(),
       _clock = clock ?? DateTime.now,
       _written = _placeOf(item.state ?? const UserState());

  final AreytoApi api;
  final Item item;

  /// The longest a moving place goes unwritten.
  final Duration every;

  /// How long a place must stay before it is written.
  final Duration settle;

  final DateTime Function() _clock;
  UserState _state;

  /// The place last written (time, unit, times finished); `null` after a write the node did not keep.
  (int?, int?, int)? _written;
  Timer? _settling;
  Timer? _due;
  bool _closed = false;

  /// Whether the end was reached and not left since: it is counted once.
  bool _ended = false;

  static (int?, int?, int) _placeOf(UserState s) => (s.positionMs, s.unit, s.played);

  /// The person's state as it stands here, written or not.
  UserState get state => _state;

  /// A time-based target's place, [length] its item's length when the target knows it; [playing] false is a pause,
  /// which writes it at once.
  void position(Duration at, {bool playing = true, Duration? length}) {
    final ms = length?.inMilliseconds ?? item.shape.stream?.durationMs;
    if (ms != null && ms > 0 && at.inMilliseconds >= ms * finishedAt) {
      finished();
      return;
    }
    if (ms != null && ms > 0 && at.inMilliseconds < ms * 0.9) _ended = false;
    _state = _state.at(positionMs: at.inMilliseconds);
    playing ? _soon() : pause();
  }

  /// A reader's place: the unit it shows. The sequence's last unit is its end.
  void unit(int index) {
    final count = item.shape.sequence?.count;
    if (count != null && count > 0 && index >= count - 1) {
      finished();
      return;
    }
    _ended = false;
    _state = _state.at(unit: index);
    _soon();
  }

  /// The end was reached: `played` once more, the place cleared, written now.
  void finished() {
    if (_ended) return;
    _ended = true;
    final s = _state;
    _state = UserState(
      played: s.played + 1,
      lastPlayed: s.lastPlayed,
      favourite: s.favourite,
      rating: s.rating,
      hidden: s.hidden,
    );
    _now();
  }

  /// Play paused, or the page was hidden: the place is written now.
  void pause() => _now();

  /// The player closed: the place is written now, and nothing after.
  Future<void> close() async {
    await _now();
    _closed = true;
  }

  Future<void> _now() {
    _settling?.cancel();
    _due?.cancel();
    _settling = _due = null;
    return _write();
  }

  void _soon() {
    if (_closed) return;
    _settling?.cancel();
    _settling = Timer(settle, _now);
    _due ??= Timer(every, _now);
  }

  Future<void> _write() async {
    if (_closed) return;
    final place = _placeOf(_state);
    if (place == _written) return;
    _written = place;
    final s = _state;
    _state = UserState(
      positionMs: s.positionMs,
      unit: s.unit,
      played: s.played,
      lastPlayed: instantText(_clock()),
      favourite: s.favourite,
      rating: s.rating,
      hidden: s.hidden,
    );
    final sent = _state;
    try {
      await api.putState(item.ref, sent);
      _placesOf(api).add((item.ref, sent));
    } on ApiRefusal {
      // Not kept: the next write sends the place again.
      if (_written == place) _written = null;
    }
  }
}
