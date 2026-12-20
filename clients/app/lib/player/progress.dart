import 'dart:async';

import '../api/api.dart';
import '../api/models.dart';

/// Keeps a person's place in an item on the node (`PUT /api/v1/items/{ref}/state`): written at once when play pauses
/// or the player closes, and between those at most once each [every] while the place moves. A place no different from
/// the last one written is not written again. The rest of the person's state is sent back as it was listed.
class ProgressKeeper {
  ProgressKeeper({required this.api, required this.item, this.every = const Duration(seconds: 30)})
    : _state = item.state ?? const UserState(),
      _written = (item.state?.positionMs, item.state?.unit);

  final AreytoApi api;
  final Item item;

  /// How long play may go on before its place is written.
  final Duration every;

  UserState _state;

  /// The place last written (time, unit); `null` after a write the node did not keep.
  (int?, int?)? _written;
  Timer? _due;
  bool _closed = false;

  /// The person's state as it stands here, written or not.
  UserState get state => _state;

  /// A time-based target's place; [playing] false is a pause, which writes it at once.
  void position(Duration at, {bool playing = true}) {
    _state = _state.at(positionMs: at.inMilliseconds);
    playing ? _soon() : pause();
  }

  /// A reader's place: the unit it shows.
  void unit(int index) {
    _state = _state.at(unit: index);
    _soon();
  }

  /// Play paused: the place is written now.
  void pause() {
    _due?.cancel();
    _due = null;
    _write();
  }

  /// The player closed: the place is written now, and nothing after.
  Future<void> close() async {
    _due?.cancel();
    _due = null;
    await _write();
    _closed = true;
  }

  void _soon() {
    if (_closed || _due != null) return;
    _due = Timer(every, () {
      _due = null;
      _write();
    });
  }

  Future<void> _write() async {
    if (_closed) return;
    final state = _state;
    final place = (state.positionMs, state.unit);
    if (place == _written) return;
    _written = place;
    try {
      await api.putState(item.ref, state);
    } on ApiRefusal {
      // Not kept: the next write sends the place again.
      if (_written == place) _written = null;
    }
  }
}
