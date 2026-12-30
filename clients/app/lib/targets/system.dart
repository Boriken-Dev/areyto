import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../player/control.dart';
import '../player/progress.dart';
import '../player/sizes.dart';
import '../strings.dart';
import '../views/failed.dart';
import 'platform_viewers.dart';
import 'target.dart';

/// The platform's own player (output `platform`): over the item as it is where the platform plays it, else over what
/// the node converts it to as it is watched.
class SystemTarget implements RenderTarget {
  SystemTarget({PlatformViewers? viewers}) : viewers = viewers ?? PlatformViewers.current;

  final PlatformViewers viewers;

  @override
  String get id => 'system';

  @override
  String get output => 'platform';

  @override
  Fit fit(Item item) {
    if (item.shape.structure == 'stream') {
      if (viewers.plays(item.format)) return const Fit(direct: true);
      if (viewers.hosts(item.format)) return const Fit(needsFormat: playlistFormat);
    }
    return Fit(reason: item.format == null ? strings.noFormat : strings.noPlayer(item.format!));
  }

  @override
  Widget open(BuildContext context, Item item, AreytoApi api, {ProgressKeeper? progress}) => SystemPlayer(
    item: item,
    api: api,
    viewers: viewers,
    progress: progress,
    control: MediaControlScope.maybeOf(context),
  );
}

/// The heights a picture can be made smaller to.
const List<int> _heights = [1080, 720, 480];

/// The platform's player over the node's best choice for it. When one cannot be played the next one is tried, and what
/// a person picks in the player's menu is asked of the node anew; the place in the item is kept over both.
class SystemPlayer extends StatefulWidget {
  const SystemPlayer({
    super.key,
    required this.item,
    required this.api,
    required this.viewers,
    this.progress,
    this.control,
  });

  final Item item;
  final AreytoApi api;
  final PlatformViewers viewers;
  final ProgressKeeper? progress;
  final MediaControl? control;

  @override
  State<SystemPlayer> createState() => _SystemPlayerState();
}

class _SystemPlayerState extends State<SystemPlayer> {
  PlayPick _pick = const PlayPick();

  /// Counts what was asked of the node: an answer to an earlier ask is dropped.
  int _asked = 0;
  Playback? _answer;

  /// The choices still to try, the one playing first.
  List<PlaybackChoice> _choices = const [];
  String? _failed;
  Duration? _at;

  /// The sizes the item is given in, as last answered.
  List<PlaySize> _sizes = const [];

  /// The player, made once for each choice: built again, a browser's would be a new element.
  Widget? _player;

  @override
  void initState() {
    super.initState();
    if (widget.item.state?.positionMs case final int ms) _at = Duration(milliseconds: ms);
    _ask();
  }

  Future<void> _ask() async {
    final asked = ++_asked;
    final pick = _pick;
    final size = pick.size;
    final ask = PlaybackAsk(
      takes: widget.viewers.takes,
      sound: pick.sound,
      maxHeight: pick.height ?? size?.height,
      maxRateKbps: size?.rateKbps,
    );
    try {
      final answer = await widget.api.playback(widget.item.ref, ask);
      if (!mounted || asked != _asked) return;
      _answer = answer;
      _choices = _toTry(answer, pick);
      _failed = _choices.isEmpty ? answer.why ?? strings.playFailed : null;
    } on ApiRefusal catch (e) {
      if (!mounted || asked != _asked) return;
      _choices = const [];
      _failed = failureWords(e);
    }
    _start();
  }

  /// What to try of [answer], in order. The node judges by codecs: an item whose codecs it does not know is as good as
  /// the player says its container is.
  List<PlaybackChoice> _toTry(Playback answer, PlayPick pick) {
    final original = answer.original;
    if (pick.original) return [?original];
    final taken = [
      for (final c in answer.choices)
        if (c.takes) c,
    ];
    final unsaid = original != null && !original.takes && !original.format.contains('codecs=');
    final link = widget.viewers.linkKbps;
    return [
      ...pick.automatic ? inOrder(taken, link) : taken,
      if (unsaid && widget.viewers.plays(original.format)) original,
    ];
  }

  void _start() {
    final choice = _choices.firstOrNull;
    setState(() {
      _player = choice == null
          ? null
          : KeyedSubtree(
              key: ValueKey('play:$_asked:${_choices.length}'),
              child: widget.viewers.player(
                choice.url,
                format: choice.format,
                sizes: choice.sizes,
                start: _at,
                onPosition: _moved,
                control: widget.control,
                onFailed: (why) => _next(choice, why),
              ),
            );
    });
    _offer(choice);
  }

  void _moved(Duration at, bool playing, [Duration? length]) {
    _at = at;
    widget.progress?.position(at, playing: playing, length: length);
  }

  /// [choice] cannot be played, and [why]: the next one is tried, from the same place.
  void _next(PlaybackChoice choice, String why) {
    if (!mounted || _choices.firstOrNull != choice) return;
    _choices = _choices.sublist(1);
    if (_choices.isEmpty) _failed = why;
    _start();
  }

  void _picked(PlayPick pick) {
    final before = _pick;
    _pick = pick;
    final choice = _choices.firstOrNull, control = widget.control;
    // Another of the sizes playing, or none held any more: the player goes on where it is.
    final goesOn =
        choice != null &&
        control != null &&
        control.holds &&
        pick.sound == before.sound &&
        !pick.original &&
        pick.height == null &&
        (pick.size == null || choice.sizes.contains(pick.size));
    if (!goesOn) return unawaited(_ask());
    control.hold(pick.size);
    _offer(choice);
  }

  /// Tells the page's menu what can be picked, after the frame: the page draws this under itself.
  void _offer(PlaybackChoice? choice) {
    final control = widget.control, answer = _answer;
    if (control == null) return;
    final height = answer?.height ?? 0, width = answer?.width ?? 0;
    // A size held may be asked of the node alone: the others are still there to pick.
    if (answer != null && _pick.size == null && _pick.height == null) {
      _sizes = answer.choices.where((c) => c.takes && c.sizes.isNotEmpty).firstOrNull?.sizes ?? const [];
    }
    final options = PlayOptions(
      picked: _pick,
      onPick: _picked,
      asItIs: choice?.original ?? false,
      sounds: answer?.sounds ?? const [],
      coded: width > 0 && height > 0 ? Size(width.toDouble(), height.toDouble()) : null,
      sizes: _sizes,
      heights: [
        if (_sizes.isEmpty)
          for (final h in _heights)
            if (h < height) h,
      ],
      note: choice == null || choice.changes.isEmpty
          ? null
          : strings.converting(
              choice.changes,
              asked: _pick.height != null || _pick.size != null || _pick.sound != null,
            ),
    );
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (!mounted) return;
      control.options = options;
      if (choice == null) control.stop();
    });
  }

  @override
  Widget build(BuildContext context) {
    final failed = _failed;
    if (_player case final Widget player) {
      final over = widget.control?.over;
      if (over == null) return player;
      // The player stays where it is in the tree, whatever comes and goes over it.
      return Stack(
        fit: StackFit.expand,
        children: [
          player,
          IgnorePointer(child: Builder(builder: over)),
        ],
      );
    }
    if (failed == null) return Center(child: Text(strings.loading));
    return Center(
      child: Column(
        mainAxisSize: MainAxisSize.min,
        children: [
          Padding(
            padding: const EdgeInsets.all(16),
            child: Text(failed, key: const ValueKey('play-failed'), textAlign: TextAlign.center),
          ),
          Wrap(
            alignment: WrapAlignment.center,
            spacing: 8,
            children: [
              TextButton(
                key: const ValueKey('try-again'),
                autofocus: true,
                onPressed: _again,
                child: Text(strings.retry),
              ),
              TextButton(
                key: const ValueKey('play-back'),
                onPressed: () => Navigator.maybePop(context),
                child: Text(strings.back),
              ),
            ],
          ),
        ],
      ),
    );
  }

  void _again() {
    setState(() => _failed = null);
    _ask();
  }
}
