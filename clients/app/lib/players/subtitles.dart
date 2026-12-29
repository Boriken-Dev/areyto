import 'dart:async';
import 'dart:math' show max;

import 'package:flutter/foundation.dart';
import 'package:flutter/scheduler.dart';
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../layout_store.dart';
import '../player/companion.dart';
import '../player/control.dart';
import 'cues.dart';
import 'subtitle_list.dart';
import 'subtitle_overlay.dart';
import 'subtitle_tracks.dart';
import 'subtitle_words.dart';

/// Where what a person chose is kept, and the last track they chose, which `c` turns on again.
const String subtitleChoiceKey = 'captions';
const String subtitleLastKey = 'captions.last';

/// How many units are kept, so that a jump back asks for nothing.
const int _kept = 6;

/// How long a busy node that says nothing of it is left before it is asked again, and the least it is left.
const Duration _busyWait = Duration(seconds: 2);
const Duration _busyLeast = Duration(seconds: 1);

/// A unit of one track.
typedef _Unit = ({String track, int n});

/// The subtitles of one opening of an item: the tracks the node offers, the one showing, its units as the film comes to
/// them, and the screen due now. While none shows it asks for nothing and draws nothing.
class Subtitles extends Companion {
  Subtitles({
    required this.item,
    required this.api,
    required this.control,
    required this.covered,
    required this.layout,
  }) {
    control.addListener(_follow);
    _follow();
  }

  final Item item;
  final AreytoApi api;
  final MediaControl control;
  final ValueListenable<double> covered;
  final LayoutStore layout;

  bool _gone = false;
  Completer<void>? _asking;
  List<SubtitleTrack> _tracks = const [];
  List<String> _names = const [];

  /// Whether the person has chosen for this opening, and what.
  bool _decided = false;
  SubtitleTrack? _decision;

  /// What `c` turned off, and whether it showed by itself; null when it turned nothing off.
  ({SubtitleTrack track, bool byItself})? _turnedOff;

  SubtitleTrack? _showing;

  final ValueNotifier<ShownScreen?> _screen = ValueNotifier(null);
  final ValueNotifier<PictureShape> _shape = ValueNotifier((shown: null, coded: null));
  late final Ticker _ticker = Ticker((_) => _look());

  final Map<_Unit, CueUnit> _held = {};

  /// How often each unit failed, and those not to be asked for as things stand.
  final Map<_Unit, int> _failures = {};
  final Set<_Unit> _barred = {};

  /// The units that failed since one was read.
  final Set<int> _inRow = {};
  _Unit? _now;
  ({_Unit unit, Completer<void> cancel})? _request;
  ({_Unit unit, Timer timer})? _wait;

  /// The tracks offered, in the node's order.
  List<SubtitleTrack> get tracks => _tracks;

  /// The track showing.
  SubtitleTrack? get showing => _decided ? _decision : _byItself();

  /// Whether the units of the track showing cannot be read.
  bool get unreadable => _inRow.length >= 3;

  /// The track that shows with no choice made for this opening.
  SubtitleTrack? _byItself() {
    final chosen = SubtitleChoice.read(layout.read(subtitleChoiceKey));
    return chosen != null ? chosen.among(_tracks) : forcedFor(_tracks, _sound());
  }

  /// The language of the sound that plays, as far as the player says.
  String? _sound() {
    final options = control.options;
    if (options == null || options.sounds.isEmpty) return null;
    final sounds = options.sounds;
    final first = max(0, sounds.indexWhere((t) => t.isDefault));
    final at = options.picked.original ? first : options.picked.sound ?? first;
    return at < sounds.length ? sounds[at].language : null;
  }

  /// Shows [track], or nothing, and keeps the choice for the next item.
  void choose(SubtitleTrack? track) {
    if (_gone) return;
    _turnedOff = null;
    _choose(track);
  }

  void _choose(SubtitleTrack? track) {
    _decided = true;
    _decision = track;
    layout.write(subtitleChoiceKey, track == null ? SubtitleChoice.off : SubtitleChoice.of(track).kept);
    if (track != null) layout.write(subtitleLastKey, SubtitleChoice.of(track).kept);
    _follow();
  }

  /// Off, or on again as last chosen.
  void toggle() {
    if (_gone || _tracks.isEmpty) return;
    final on = showing;
    if (on != null) {
      final byItself = !_decided && SubtitleChoice.read(layout.read(subtitleChoiceKey)) == null;
      _turnedOff = (track: on, byItself: byItself);
      _choose(null);
      return;
    }
    final before = _turnedOff;
    _turnedOff = null;
    if (before != null && before.byItself) {
      // Back to showing by itself, which follows the sound.
      _decided = false;
      _follow();
      return;
    }
    final last = SubtitleChoice.read(layout.read(subtitleLastKey));
    final track =
        before?.track ??
        (last != null
            ? last.among(_tracks)
            : _tracks.where((t) => t.isDefault).firstOrNull ??
                  _tracks.where((t) => !t.forced).firstOrNull ??
                  _tracks.first);
    if (track != null) _choose(track);
  }

  /// Asks what the item comes with, once, and only when its own playing is under way.
  Future<void> _ask() async {
    if (_asking != null || !control.attached || (control.duration == null && !control.playing)) return;
    final asking = _asking = Completer<void>();
    List<OutputOffer> offers;
    try {
      offers = await api.outputs(item.ref, cancel: asking.future);
    } on Exception {
      // A node that cannot say, or an older one: there are none.
      return;
    }
    if (_gone) return;
    _tracks = [
      for (final offer in offers)
        if (offer.format == cuesFormat && offer.path.isNotEmpty) SubtitleTrack.of(offer),
    ];
    if (_tracks.isEmpty) return;
    _names = trackNames(_tracks);
    notifyListeners();
    _follow();
  }

  /// Takes in what the player says.
  void _follow() {
    if (_gone) return;
    unawaited(_ask());
    _shape.value = (shown: control.picture, coded: control.options?.coded);
    final track = showing;
    if (track?.id != _showing?.id) {
      _showing = track;
      _inRow.clear();
      _now = null;
      notifyListeners();
    }
    final ticks = track != null && control.attached && control.playing;
    if (ticks && !_ticker.isActive) {
      _ticker.start();
    } else if (!ticks && _ticker.isActive) {
      _ticker.stop();
    }
    _look();
  }

  /// Puts up the screen due now and sees to the units it needs.
  void _look() {
    final track = _showing;
    if (_gone || track == null || !control.attached) {
      _screen.value = null;
      _drop();
      return;
    }
    final at = control.now;
    final unit = (track: track.id, n: at.inMilliseconds ~/ cueUnitMs);
    if (unit != _now) {
      _now = unit;
      // A unit that failed is tried once more when it is come to again.
      if ((_failures[unit] ?? 0) < 2) _barred.remove(unit);
      if (_held.remove(unit) case final CueUnit held) _held[unit] = held;
    }
    final screen = _held[unit]?.at(at);
    _screen.value = screen == null ? null : ShownScreen(track.id, screen);
    _fetch(track, unit.n);
  }

  /// Whether [track] has a unit [n].
  bool _has(SubtitleTrack track, int n) {
    final units = track.units;
    if (units != null) return n < units;
    final length = control.duration;
    return length == null || n * cueUnitMs < length.inMilliseconds;
  }

  /// Asks for the unit now, then the next, one at a time.
  void _fetch(SubtitleTrack track, int now) {
    final wanted = [
      for (final n in [now, now + 1])
        if (_has(track, n)) (track: track.id, n: n),
    ];
    final next = wanted.where((u) => !_held.containsKey(u) && !_barred.contains(u)).firstOrNull;
    final request = _request;
    // What is no longer wanted is dropped, and so is the next one where the one due now is missing.
    if (request != null && (!wanted.contains(request.unit) || (next != null && next != request.unit))) {
      request.cancel.complete();
      _request = null;
    }
    final wait = _wait;
    if (wait != null && wait.unit != next) {
      wait.timer.cancel();
      _wait = null;
    }
    if (next == null || _request != null || _wait != null) return;
    final cancel = Completer<void>();
    _request = (unit: next, cancel: cancel);
    unawaited(_read(track, next, cancel));
  }

  Future<void> _read(SubtitleTrack track, _Unit unit, Completer<void> cancel) async {
    CueUnit? read;
    ApiRefusal? refused;
    try {
      read = CueUnit.read(await api.read(track.unit(unit.n), accept: cuesFormat, cancel: cancel.future));
    } on ApiRefusal catch (e) {
      refused = e;
    } on Exception {
      // Counted as any other failure.
    }
    if (_gone || cancel.isCompleted) return;
    _request = null;
    if (refused?.status == 503) {
      final asked = refused?.retryAfter ?? _busyWait;
      _wait = (
        unit: unit,
        timer: Timer(asked < _busyLeast ? _busyLeast : asked, () {
          _wait = null;
          _look();
        }),
      );
      return;
    }
    final could = unreadable;
    if (read == null) {
      _failures[unit] = (_failures[unit] ?? 0) + 1;
      _barred.add(unit);
      _inRow.add(unit.n);
    } else {
      _inRow.clear();
      _held[unit] = read;
      while (_held.length > _kept) {
        _held.remove(_held.keys.first);
      }
    }
    if (could != unreadable) notifyListeners();
    _look();
  }

  /// Drops what is being asked for and waited on.
  void _drop() {
    _request?.cancel.complete();
    _request = null;
    _wait?.timer.cancel();
    _wait = null;
  }

  @override
  Widget? button(BuildContext context, VoidCallback used) {
    if (_tracks.isEmpty) return null;
    final at = _place(showing);
    return IconButton(
      key: const ValueKey('player-subtitles'),
      tooltip: subtitleWords.button(at == null ? subtitleWords.off : _names[at]),
      icon: Icon(at == null ? Icons.subtitles_off_outlined : Icons.subtitles),
      onPressed: () => _list(context, used),
    );
  }

  int? _place(SubtitleTrack? track) {
    final at = track == null ? -1 : _tracks.indexOf(track);
    return at < 0 ? null : at;
  }

  Future<void> _list(BuildContext context, VoidCallback used) async {
    used();
    await showModalBottomSheet<void>(
      context: context,
      useSafeArea: true,
      isScrollControlled: true,
      builder: (sheet) => ListenableBuilder(
        listenable: this,
        builder: (_, _) => SubtitleList(
          names: _names,
          showing: _place(showing),
          unreadable: unreadable,
          onPick: (at) {
            Navigator.of(sheet).pop();
            choose(at == null ? null : _tracks[at]);
          },
        ),
      ),
    );
    if (!_gone) used();
  }

  @override
  Widget overlay(BuildContext context) => SubtitleOverlay(screen: _screen, shape: _shape, covered: covered);

  @override
  Map<ShortcutActivator, VoidCallback> get keys => {
    if (_tracks.isNotEmpty) const SingleActivator(LogicalKeyboardKey.keyC, includeRepeats: false): toggle,
  };

  @override
  void dispose() {
    _gone = true;
    control.removeListener(_follow);
    final asking = _asking;
    if (asking != null && !asking.isCompleted) asking.complete();
    _drop();
    _ticker.dispose();
    _held.clear();
    _screen.value = null;
    _screen.dispose();
    _shape.dispose();
    super.dispose();
  }
}
