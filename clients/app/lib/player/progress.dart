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

/// Keeps a person's place in an item on the node (`PUT /api/v1/items/{ref}/state/place`, which changes nothing else
/// of their state). A place is written once it has settled for [settle], at most [every] apart while it keeps moving,
/// and at once when play pauses, the page is hidden or the player closes. Reaching the end ([finishedAt] of a stream's
/// length, or a sequence's last unit) counts it once and takes the place back. A place no different from the last one
/// written is not written again; what the node answers is the person's state from then on.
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

  /// When a place was played, for a node that takes only the whole state.
  final DateTime Function() _clock;
  UserState _state;

  /// The place last written (time, unit); `null` after a write the node did not keep.
  (int?, int?)? _written;
  Timer? _settling;
  Timer? _due;
  bool _closed = false;

  /// Whether the end was reached and not left since: it is counted once.
  bool _ended = false;

  /// The ends reached that the node is not yet known to have counted.
  int _ends = 0;

  /// The node's count before the first of them was sent; `null` until it is.
  int? _playedBefore;

  /// Whether the node has no route for the place alone.
  bool _whole = false;

  /// The writes, one after another: the node gets them in the order made.
  Future<void> _sending = Future.value();

  static (int?, int?) _placeOf(UserState s) => (s.positionMs, s.unit);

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
    _ends++;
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
  Future<void> close() {
    final written = _now();
    _closed = true;
    return written;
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

  Future<void> _write() {
    if (_closed) return _sending;
    return _sending = _sending.then((_) => _send(), onError: (Object _) => _send());
  }

  Future<void> _send() async {
    try {
      while (_ends > 0) {
        await _sendEnd();
      }
      final place = _placeOf(_state);
      if (place == _written) return;
      _written = place;
      _kept(await _put(place.$1, place.$2), sent: place);
    } on ApiRefusal {
      // Not kept: the next write sends it again.
      _written = null;
    }
  }

  /// Sends one end. A send that failed may still have been kept, so the node's count is read first: an end it has
  /// counted is not sent again.
  Future<void> _sendEnd() async {
    var kept = await api.state(item.ref);
    final before = _playedBefore ??= kept.played;
    if (kept.played <= before) kept = await _put(null, null, finished: true, read: kept);
    _ends--;
    _playedBefore = null;
    _written = (null, null);
    _kept(kept, sent: (null, null));
  }

  /// Writes a place. A node older than the route for it takes only the whole state: the one it keeps is read ([read]
  /// when just read) and the place changed in that.
  Future<UserState> _put(int? positionMs, int? unit, {bool finished = false, UserState? read}) async {
    if (!_whole) {
      try {
        return await api.putPlace(item.ref, positionMs: positionMs, unit: unit, finished: finished);
      } on ApiRefusal catch (e) {
        if (e.status != 404 && e.status != 405) rethrow;
      }
    }
    final was = read ?? await api.state(item.ref);
    _whole = true;
    return api.putState(
      item.ref,
      UserState(
        positionMs: positionMs,
        unit: unit,
        played: was.played + (finished ? 1 : 0),
        lastPlayed: instantText(_clock()),
        favourite: was.favourite,
        rating: was.rating,
        hidden: was.hidden,
      ),
    );
  }

  /// [kept] is the node's state after the place [sent] was written; a place moved here since is newer and stays.
  void _kept(UserState kept, {required (int?, int?) sent}) {
    final (positionMs, unit) = _placeOf(_state);
    _state = (positionMs, unit) == sent
        ? kept
        : UserState(
            positionMs: positionMs,
            unit: unit,
            played: kept.played,
            lastPlayed: kept.lastPlayed,
            favourite: kept.favourite,
            rating: kept.rating,
            hidden: kept.hidden,
          );
    _placesOf(api).add((item.ref, kept));
  }
}
