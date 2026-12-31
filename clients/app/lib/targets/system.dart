import 'dart:async';

import 'package:caney/playback.dart';
import 'package:caney_player/caney_player.dart';
import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../elsewhere/here.dart';
import '../layout_store.dart';
import '../player/desk.dart';
import '../player/progress.dart';
import '../player/sizes.dart';
import '../players/start.dart';
import '../strings.dart';
import '../views/failed.dart';
import 'takes.dart';
import 'target.dart';

/// Where what the link carried last is kept, in kilobits a second.
const String linkKey = 'link';

/// How long a choice is given to show: a node may be long over its first piece, and a slow disk over a file.
const Duration choicePatience = Duration(seconds: 60);

/// The size a player begins with while nothing is known of the link.
const int _beginAt = 3000000;

/// The shared player (output `platform`): over the item as it is where this device plays it, else over what the node
/// converts it to as it is watched.
class SystemTarget implements RenderTarget {
  SystemTarget({this._links});

  final LayoutStore? _links;

  /// What the link to the node carried is kept here.
  late final LayoutStore links = _links ?? LayoutStore.lasting();

  /// The formats this device plays, as the node is told them, each with every codec of it.
  late final Future<List<String>> takes = takesOf(AppPlayer.plays, playlists: AppPlayer.use(Packaging.hls).reads);

  @override
  String get id => 'system';

  @override
  String get output => 'platform';

  @override
  Fit fit(Item item) {
    final family = (item.format ?? '').split('/').first.toLowerCase();
    if (item.shape.structure == 'stream' &&
        (family == 'video' || family == 'audio') &&
        (AppPlayer.use(Packaging.file).reads || AppPlayer.use(Packaging.hls).reads)) {
      return const Fit(plays: true);
    }
    return Fit(reason: item.format == null ? strings.noFormat : strings.noPlayer(item.format!));
  }

  @override
  Widget open(BuildContext context, Item item, AreytoApi api, {ProgressKeeper? progress}) => SystemPlayer(
    item: item,
    api: api,
    target: this,
    progress: progress,
    desk: PlayerDeskScope.maybeOf(context),
    pages: PlayerPagesScope.maybeOf(context),
    start: PlayStartScope.maybeOf(context),
  );
}

/// The way [choice] is opened. [asSaid] false tries it whatever the device says of its codecs.
PlayerWay wayFor(PlaybackChoice choice, {bool asSaid = true}) {
  final list = isPlaylist(choice.format);
  // A playlist's codecs are asked of the player as what its segments are.
  final segments = choice.format.contains('codecs=')
      ? 'video/mp4${choice.format.substring(choice.format.indexOf(';'))}'
      : null;
  return PlayerWay(
    name: choice.how,
    address: Uri.base.resolve(choice.url),
    packaging: list ? Packaging.hls : Packaging.file,
    codecs: !asSaid
        ? null
        : list
        ? segments
        : choice.format,
    patience: choicePatience,
  );
}

/// The heights a picture can be made smaller to.
const List<int> _heights = [1080, 720, 480];

/// The player over the node's choices for it, tried in order. What a person picks in the player's menu is asked of the
/// node anew; the place in the item is kept over both.
class SystemPlayer extends StatefulWidget {
  const SystemPlayer({
    super.key,
    required this.item,
    required this.api,
    required this.target,
    this.progress,
    this.desk,
    this.pages,
    this.start,
  });

  final Item item;
  final AreytoApi api;
  final SystemTarget target;
  final ProgressKeeper? progress;
  final PlayerDesk? desk;

  /// What opens it, where the item may play on a device; without it it opens itself.
  final PlayerPages? pages;

  /// What the open player starts an item with; without it the item's own.
  final PlayStart? start;

  @override
  State<SystemPlayer> createState() => _SystemPlayerState();
}

class _SystemPlayerState extends State<SystemPlayer> implements PagePlayer {
  PlayPick _pick = const PlayPick();

  /// Counts what was asked of the node: an answer to an earlier ask is dropped.
  int _asked = 0;
  Playback? _answer;

  /// The player, made at the first way to open.
  AppPlayer? _player;

  /// The choices the player was given, in its order.
  List<(PlaybackChoice, PlayerWay)> _ways = const [];

  /// The way the menu was last told of.
  PlayerWay? _offered;
  PlayerPhase _phase = PlayerPhase.idle;

  /// Set while the player is told to open or close: what it says then is of no place in the item.
  bool _busy = false;

  /// Set while the player is closed for the item to go to a device.
  bool _leaving = false;

  /// Whether the next way opened stands paused.
  bool _paused = false;

  /// The open asked of the page, until a way has opened or none will.
  Completer<PlayerWay?>? _asking;
  bool _hushed = false;
  String? _failed;
  Duration? _at;

  /// The sizes the item is given in, as last answered.
  List<PlaySize> _sizes = const [];

  @override
  void initState() {
    super.initState();
    if (widget.item.state?.positionMs case final int ms) _at = Duration(milliseconds: ms);
    final pages = widget.pages;
    if (pages == null) {
      _ask();
      return;
    }
    // After the frame: the page this one replaces has gone by then.
    WidgetsBinding.instance.addPostFrameCallback((_) {
      scheduleMicrotask(() {
        if (!mounted) return;
        pages.attach(this);
        pages.openHere(this, start: _at);
      });
    });
  }

  @override
  String get ref => widget.item.ref;

  @override
  AppPlayer get player => _player ??= _make();

  @override
  Future<PlayerWay?> open({Duration? start, required bool paused}) {
    _answered(null);
    final asking = _asking = Completer<PlayerWay?>();
    _at = start;
    _paused = paused;
    if (_failed != null) setState(() => _failed = null);
    _ask();
    return asking.future;
  }

  void _answered(PlayerWay? way) {
    final asking = _asking;
    _asking = null;
    asking?.complete(way);
  }

  @override
  void leaving() {
    _moved();
    widget.progress?.pause();
    _leaving = true;
  }

  @override
  void left() => _leaving = false;

  @override
  void dispose() {
    _answered(null);
    widget.pages?.detach(this);
    final player = _player;
    if (player != null) {
      player.state.removeListener(_told);
      player.position.removeListener(_moved);
      widget.desk?.drop(player);
      unawaited(player.dispose());
    }
    super.dispose();
  }

  int? get _linkKbps => int.tryParse(widget.target.links.read(linkKey) ?? '');

  Future<void> _ask() async {
    final asked = ++_asked;
    try {
      final takes = await widget.target.takes;
      if (!mounted || asked != _asked) return;
      Future<Playback> node(PlayPick pick) {
        final size = pick.size;
        return widget.api.playback(
          widget.item.ref,
          PlaybackAsk(
            takes: takes,
            sound: pick.sound,
            maxHeight: pick.height ?? size?.height,
            maxRateKbps: size?.rateKbps,
          ),
        );
      }

      final start = widget.start;
      final (answer, pick) = start == null ? (await node(_pick), _pick) : await start.answerFor(_pick, node);
      if (!mounted || asked != _asked) return;
      final choices = await _toTry(answer, pick);
      if (!mounted || asked != _asked) return;
      _pick = pick;
      _answer = answer;
      if (choices.isEmpty) {
        _fail(answer.why ?? strings.playFailed);
      } else {
        _open(choices, asSaid: !pick.original);
      }
    } on ApiRefusal catch (e) {
      if (!mounted || asked != _asked) return;
      _fail(failureWords(e));
    }
  }

  /// What to try of [answer], in order. The node judges by codecs: an item whose codecs it does not know is as good as
  /// the player says its container is.
  Future<List<PlaybackChoice>> _toTry(Playback answer, PlayPick pick) async {
    final original = answer.original;
    if (pick.original) return [?original];
    final taken = [
      for (final c in answer.choices)
        if (c.takes) c,
    ];
    final unsaid =
        original != null &&
        !original.takes &&
        !original.format.contains('codecs=') &&
        await AppPlayer.plays(Packaging.file, original.format) != Plays.no;
    return [...pick.automatic ? inOrder(taken, _linkKbps) : taken, if (unsaid) original];
  }

  AppPlayer _make() {
    final player = AppPlayer();
    player.state.addListener(_told);
    player.position.addListener(_moved);
    return player;
  }

  void _open(List<PlaybackChoice> choices, {required bool asSaid}) {
    final player = this.player;
    final asked = _asked;
    widget.desk?.take(player);
    final kbps = _linkKbps;
    setState(() {
      _failed = null;
      _ways = [for (final c in choices) (c, wayFor(c, asSaid: asSaid))];
    });
    _offered = _ways.first.$2;
    _phase = PlayerPhase.opening;
    _busy = true;
    final opened = player.open(
      [for (final (_, way) in _ways) way],
      start: _at == Duration.zero ? null : _at,
      paused: _paused,
      hasPicture: !(widget.item.format ?? '').toLowerCase().startsWith('audio/'),
      linkBitsPerSecond: kbps == null ? null : kbps * 1000,
      beginAtBitsPerSecond: kbps == null ? _beginAt : null,
    );
    _busy = false;
    unawaited(
      opened.then(
        (way) {
          if (asked == _asked) _answered(way);
        },
        onError: (Object _) {
          if (asked == _asked) _answered(null);
        },
      ),
    );
    _offer(_ways.first.$1);
  }

  /// Nothing plays, and [why].
  void _fail(String why) {
    final player = _player;
    if (player != null && player.state.value.phase != PlayerPhase.failed) {
      _busy = true;
      unawaited(player.close());
      _busy = false;
    }
    setState(() {
      _failed = why;
      _ways = const [];
    });
    widget.desk?.stop();
    _offer(null);
    _answered(null);
  }

  /// The choice the player plays, or tries now.
  PlaybackChoice? get _choice {
    final way = _player?.state.value.way;
    return (_ways.where((w) => w.$2 == way).firstOrNull ?? _ways.firstOrNull)?.$1;
  }

  String _whyNot(List<PlayerFailure> failures) => switch (failures.lastOrNull?.problem) {
    PlayerProblem.scriptNotLoaded => strings.noPlaylistPlayer,
    _ => strings.playFailed,
  };

  void _told() {
    if (_busy || _leaving) return;
    final player = _player!;
    final state = player.state.value;
    final before = _phase;
    _phase = state.phase;
    if (state.phase == PlayerPhase.failed) {
      if (_failed == null) _fail(_whyNot(state.failures));
      return;
    }
    if (state.way != null && state.way != _offered) {
      _offered = state.way;
      _offer(_choice);
    }
    // A browser that withholds the sound until a press is left paused, for that press to start.
    if (state.silenced && !_hushed) unawaited(player.pause());
    _hushed = state.silenced;
    if (state.phase != before && (state.phase == PlayerPhase.paused || state.phase == PlayerPhase.ended)) _moved();
    // Kept while the next way opens, which knows none yet.
    if (state.pictureSize case final size?) widget.desk?.picture = size;
  }

  void _moved() {
    final player = _player;
    if (_busy || _leaving || player == null) return;
    final state = player.state.value;
    final playing = switch (state.phase) {
      PlayerPhase.playing || PlayerPhase.waiting => true,
      PlayerPhase.paused || PlayerPhase.ended => false,
      _ => null,
    };
    if (playing == null) return;
    _measured(player, state);
    final at = _at = player.position.value;
    // A stream whose length was never learned still ends: its end is its length.
    widget.progress?.position(
      at,
      playing: playing,
      length: state.length ?? (state.phase == PlayerPhase.ended ? at : null),
    );
  }

  /// Keeps what the link carries, over visits, for the next item to begin with.
  void _measured(AppPlayer player, PlayerState state) {
    final way = state.way;
    if (way == null) return;
    final bits = player.linkTo(way.address)?.bitsPerSecond;
    if (bits != null && bits >= 1000) widget.target.links.write(linkKey, '${bits ~/ 1000}');
  }

  void _picked(PlayPick pick) {
    final before = _pick;
    _pick = pick;
    _paused = false;
    widget.start?.picked(before, pick, _answer);
    final player = _player, choice = _choice, state = player?.state.value;
    // Another of the sizes playing, or none held any more: the player goes on where it is.
    final goesOn =
        choice != null &&
        state != null &&
        state.can.contains(PlayerAction.hold) &&
        state.sizes.length > 1 &&
        choice.sizes.isNotEmpty &&
        pick.sound == before.sound &&
        !pick.original &&
        pick.height == null &&
        (pick.size == null || choice.sizes.contains(pick.size));
    if (!goesOn) return unawaited(_ask());
    final size = pick.size;
    unawaited(player!.hold(size == null ? null : sizeAmong(size, state.sizes)));
    _offer(choice);
  }

  /// Tells the page's menu what can be picked.
  void _offer(PlaybackChoice? choice) {
    final desk = widget.desk, answer = _answer;
    if (desk == null) return;
    final height = answer?.height ?? 0, width = answer?.width ?? 0;
    // A size held may be asked of the node alone: the others are still there to pick.
    if (answer != null && _pick.size == null && _pick.height == null) {
      _sizes = answer.choices.where((c) => c.takes && c.sizes.isNotEmpty).firstOrNull?.sizes ?? const [];
    }
    desk.options = PlayOptions(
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
  }

  @override
  Widget build(BuildContext context) {
    final failed = _failed;
    final player = _player;
    if (player != null && _ways.isNotEmpty) {
      final picture = PictureSurface(host: player.host);
      final over = widget.desk?.over;
      if (over == null) return picture;
      // The picture stays where it is in the tree, whatever comes and goes over it.
      return Stack(
        fit: StackFit.expand,
        children: [
          picture,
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
    final pages = widget.pages;
    pages == null ? _ask() : pages.openHere(this, start: _at);
  }
}
