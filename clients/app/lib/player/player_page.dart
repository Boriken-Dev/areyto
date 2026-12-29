import 'dart:math' show max;

import 'package:caney/caney.dart' show PlayingInfo, PlayingPicture, WindowFullscreen;
import 'package:caney/shell.dart'
    show PictureEdge, PictureFrame, PictureLayers, PictureList, ShellReach, ShellReachScope, Steering, isOk;
import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../layout_store.dart';
import '../players/companion.dart';
import '../players/track_label.dart';
import '../strings.dart';
import '../targets/picture.dart';
import '../targets/registry.dart';
import '../views/artwork.dart';
import 'companion.dart';
import 'control.dart';
import 'list_row.dart';
import 'outside.dart';
import 'picture_keys.dart';
import 'sizes.dart';
import 'transport.dart';

/// Where each chapter of [chapters] that is a time range starts.
List<Duration> chapterMarks(List<Chapter> chapters) => [
  for (final c in chapters)
    if (c.selector.start case final Duration at) at,
];

/// The chapter [at] falls in, by the chapters' starts; `null` before the first.
int? chapterAt(List<Chapter> chapters, Duration at) {
  int? found;
  for (var i = 0; i < chapters.length; i++) {
    final start = chapters[i].selector.start;
    if (start != null && start <= at) found = i;
  }
  return found;
}

/// The lists the page's own buttons open over the picture.
const String _chapterListId = 'chapters';
const String _optionListId = 'options';

/// How far the ground of a bar fades out over the picture past the bar, in logical pixels: caney's, which its `covered`
/// leaves out.
const double _fade = 48;

/// The arrows, which with OK are what brings the bars from the picture.
final Set<LogicalKeyboardKey> _arrows = {
  LogicalKeyboardKey.arrowUp,
  LogicalKeyboardKey.arrowDown,
  LogicalKeyboardKey.arrowLeft,
  LogicalKeyboardKey.arrowRight,
};

/// The middle of the window: where a tap shows or hides the bars over a picture with buttons of its own.
Rect _middle(Size size) =>
    Rect.fromCenter(center: size.center(Offset.zero), width: size.width * 0.5, height: size.height * 0.6);

/// Plays an item over the whole window, in caney's [PictureFrame]: what plays it edge to edge, and the page's bars and
/// lists over it. A tap in the middle shows or hides the bars over anything, and over a moving picture that plays they
/// also go by themselves. A stream the app's controls drive has a scrubber with the chapters marked on it, and beside
/// the full screen button that of what goes along with it ([accompany]). A still opened from a [set] steps through the
/// set's stills.
class PlayerPage extends StatefulWidget {
  const PlayerPage({
    super.key,
    required this.item,
    required this.api,
    required this.registry,
    this.chapters = const [],
    this.set = const [],
    this.hideAfter = const Duration(seconds: 3),
    this.fullscreenOf = WindowFullscreen.of,
    this.system = const PlayerSystem(),
    this.layout,
    this.accompany = companionFor,
  });

  final Item item;
  final AreytoApi api;
  final TargetRegistry registry;
  final List<Chapter> chapters;

  /// The items it was opened among: a still steps to the next and previous still of them.
  final List<Item> set;

  /// How long the bars stay over a moving picture that plays.
  final Duration hideAfter;

  /// The full screen of the window this is drawn in; null where the window has none to ask for, as on a phone, whose app
  /// fills the screen already.
  final WindowFullscreen? Function(BuildContext context) fullscreenOf;

  /// Where the media keys and a screen that stays on are asked for.
  final PlayerSystem system;

  /// Where a person's choices about playing are kept; the browser's storage, or memory, when unset.
  final LayoutStore? layout;

  /// What goes along with each opening of an item.
  final CompanionMaker accompany;

  @override
  State<PlayerPage> createState() => _PlayerPageState();
}

class _PlayerPageState extends State<PlayerPage> {
  final MediaControl _control = MediaControl();
  late final PlayerOutside _outside = PlayerOutside(system: widget.system, control: _control);
  late Item _item = widget.item;
  int _opened = 0;
  WindowFullscreen? _fullscreen;

  /// Whether this page asked for the full screen, and so gives it back when it goes.
  bool _filled = false;

  late final LayoutStore _layout = widget.layout ?? LayoutStore.lasting();

  /// What lies over the picture, and whether the bars may go by themselves.
  final PictureLayers _layers = PictureLayers();
  final ValueNotifier<bool> _moves = ValueNotifier(false);

  /// How far the bars, or a list at the foot, reach into the picture's space, which starts inside [_safe].
  final ValueNotifier<EdgeInsets> _covered = ValueNotifier(EdgeInsets.zero);
  EdgeInsets _safe = EdgeInsets.zero;

  /// The keys the picture has a use for, and where the keyboard goes among the bars.
  final PictureKeys _pictureKeys = PictureKeys();
  final FocusNode _playFocus = FocusNode(debugLabel: 'player play');

  /// What goes along with the item open.
  late Companion _companion;

  /// What plays the item, made once per opening: built again, a browser's player would be a new element.
  late Widget _player = _makePlayer();

  Widget _makePlayer() => MediaControlScope(
    control: _control,
    child: StillSetScope(
      onNext: _step(1),
      onPrevious: _step(-1),
      child: PictureKeysScope(
        keys: _pictureKeys,
        child: SafeArea(
          child: ItemPlayer(key: ValueKey('player:$_opened'), item: _item, registry: widget.registry, api: widget.api),
        ),
      ),
    ),
  );

  /// The stills of the set, in its order.
  late final List<Item> _stills = [
    for (final i in widget.set)
      if (showsStill(i)) i,
  ];

  /// Moves [by] stills through the set, or `null` when there is no still that way.
  VoidCallback? _step(int by) {
    final at = _stills.indexWhere((i) => i.ref == _item.ref);
    if (at < 0 || at + by < 0 || at + by >= _stills.length) return null;
    return () => _open(_stills[at + by]);
  }

  void _open(Item item) => setState(() {
    _companion.dispose();
    _item = item;
    _opened++;
    _accompany();
    _player = _makePlayer();
  });

  void _accompany() {
    _companion = widget.accompany(item: _item, api: widget.api, control: _control, covered: _covered, layout: _layout);
    _control.over = _companion.overlay;
  }

  /// What the frame says is covered, and a bar's fade past it, less the safe area, which the picture's space is already
  /// inside.
  void _cover() {
    final covered = _layers.covered.value;
    _covered.value = EdgeInsets.only(
      top: covered.top > 0 ? max(0, covered.top + _fade - _safe.top) : 0,
      bottom: covered.bottom > 0 ? max(0, covered.bottom + _fade - _safe.bottom) : 0,
    );
  }

  /// Whether a picture moves under the bars: a stream the page drives, playing, that is not sound alone.
  bool get _moving => _control.attached && _control.playing && !_sound;

  bool get _sound => (_item.format ?? '').toLowerCase().startsWith('audio/');

  void _changed() {
    _moves.value = _moving;
    // Nothing plays, and words with a button say why: the bars stay, as there may be nothing to bring them back.
    _layers.holdControls(_control.stopped);
    _outside.tell(opened: _opened, info: _info, awake: _moving, why: strings.keepAwakeReason);
  }

  /// What the system shows of the item. The browser fetches the picture itself, with its cookie and no bearer.
  PlayingInfo _info() {
    final role = widget.api.headers.isEmpty ? _item.artIn(ArtUse.square) : null;
    return PlayingInfo(
      title: _item.title ?? strings.untitled,
      pictures: [if (role != null) PlayingPicture.address(Uri.parse(widget.api.artworkUrl(_item.ref, role)))],
    );
  }

  @override
  void initState() {
    super.initState();
    SystemChrome.setEnabledSystemUIMode(SystemUiMode.immersiveSticky);
    _control.addListener(_changed);
    _layers.covered.addListener(_cover);
    _accompany();
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _fullscreen = widget.fullscreenOf(context);
    _safe = MediaQuery.paddingOf(context);
  }

  @override
  void dispose() {
    if (_filled) _fullscreen?.request(false);
    _outside.dispose();
    _companion.dispose();
    _control
      ..removeListener(_changed)
      ..dispose();
    _layers.covered.removeListener(_cover);
    _layers.dispose();
    _moves.dispose();
    _covered.dispose();
    _playFocus.dispose();
    if (widget.layout == null) _layout.dispose();
    SystemChrome.setEnabledSystemUIMode(SystemUiMode.edgeToEdge);
    super.dispose();
  }

  /// The keys wherever the keyboard is in the frame, but those a focused button or a list walks by.
  KeyEventResult _key(FocusNode node, KeyEvent event) {
    for (final MapEntry(key: chord, value: act) in _companion.keys.entries) {
      if (chord.accepts(event, HardwareKeyboard.instance)) {
        act();
        return KeyEventResult.handled;
      }
    }
    final answer = _pictureKeys.use?.call(node, event) ?? KeyEventResult.ignored;
    if (answer == KeyEventResult.ignored && event is KeyDownEvent) {
      final key = event.logicalKey;
      if (isOk(key) || _arrows.contains(key)) _toPlay();
    }
    return answer;
  }

  /// OK or an arrow on the picture: the frame shows the bars and gives the keyboard to the first control of the foot,
  /// and it is to be on play.
  void _toPlay() {
    final picture = FocusManager.instance.primaryFocus;
    final binding = WidgetsBinding.instance;
    // The frame moves the keyboard at the end of the next frame: it is moved on at the end of the one after.
    binding.addPostFrameCallback((_) {
      binding
        ..addPostFrameCallback((_) {
          if (!mounted || _playFocus.context == null) return;
          if (FocusManager.instance.primaryFocus != picture) _playFocus.requestFocus();
        })
        ..ensureVisualUpdate();
    });
  }

  /// Fills the screen or gives it back. A browser grants it only straight from the click.
  void _fill(WindowFullscreen window) {
    _filled = !window.value;
    window.request(_filled);
  }

  /// The button that fills the screen, where the window can.
  Widget? _fillButton() {
    final window = _fullscreen;
    if (window == null) return null;
    return ValueListenableBuilder(
      valueListenable: window,
      builder: (context, on, _) => IconButton(
        key: const ValueKey('player-fullscreen'),
        tooltip: on ? strings.leaveFullScreen : strings.fullScreen,
        icon: Icon(on ? Icons.fullscreen_exit : Icons.fullscreen),
        onPressed: () => _fill(window),
      ),
    );
  }

  /// Moves to [chapter]: a seek when the controls drive a stream, else the item opened again at its start.
  void _jump(Chapter chapter) {
    final start = chapter.selector.start;
    if (start != null && _control.attached) {
      _control.seek(start);
    } else {
      _open(atChapter(_item, chapter));
    }
  }

  /// The lists over the picture, each while there is something in it: the frame closes one that goes.
  Map<String, PictureList> _lists(CompanionList? along) {
    final options = _control.options;
    PictureList list(WidgetBuilder builder) => PictureList(edge: PictureEdge.end, builder: builder);
    return {
      if (widget.chapters.isNotEmpty)
        _chapterListId: list(
          (_) => ChapterList(
            chapters: widget.chapters,
            current: chapterAt(widget.chapters, _control.position),
            onPick: (chapter) {
              _layers.close();
              _jump(chapter);
            },
          ),
        ),
      if (options != null)
        _optionListId: list(
          (_) => PlayOptionList(
            options: options,
            playing: _control.size,
            onPick: (pick) {
              _layers.close();
              options.onPick(pick);
            },
          ),
        ),
      if (along != null) along.id: list(along.builder),
    };
  }

  @override
  Widget build(BuildContext context) => ShellReachScope(
    // A remote is known by its keys: it then walks the bars, and Back takes a list, then the bars, then the page.
    reach: const ShellReach(steering: Steering.automatic),
    child: Scaffold(
      backgroundColor: Colors.black,
      body: ListenableBuilder(
        listenable: Listenable.merge([_control, _companion]),
        builder: (context, player) => _frame(context, player!),
        child: _player,
      ),
    ),
  );

  Widget _frame(BuildContext context, Widget player) {
    final drives = _control.attached;
    final along = _companion.list(_layers.close);
    return PictureFrame(
      layers: _layers,
      picture: Stack(
        key: const ValueKey('player-surface'),
        fit: StackFit.expand,
        children: [
          if (_sound) _art(),
          // A platform's player can take the focus over the whole picture, where the bars' arrows would end.
          ExcludeFocus(excluding: drives, child: player),
        ],
      ),
      mayHide: _moves,
      hideAfter: widget.hideAfter,
      // Over the reader and the still view, whose edges and corners hold their own buttons, only a tap in the middle.
      tapArea: drives ? null : _middle,
      top: _top(context),
      bottom: drives ? _transport(context, along) : null,
      lists: _lists(along),
      onKey: _key,
    );
  }

  /// A sound's cover, behind what plays it.
  Widget _art() => Center(
    child: FractionallySizedBox(
      widthFactor: 0.6,
      heightFactor: 0.6,
      child: Center(
        child: AspectRatio(
          key: const ValueKey('sound-picture'),
          aspectRatio: 1,
          child: ClipRRect(
            borderRadius: BorderRadius.circular(16),
            child: ItemArt(item: _item, api: widget.api, roles: ArtUse.square, iconSize: 96),
          ),
        ),
      ),
    ),
  );

  Widget _top(BuildContext context) => Padding(
    padding: const EdgeInsets.symmetric(vertical: 4),
    child: Row(
      children: [
        IconButton(
          tooltip: strings.back,
          icon: const Icon(Icons.arrow_back),
          // The arrow leaves; Back is what takes a list or the bars first.
          onPressed: () => Navigator.pop(context),
        ),
        Expanded(
          child: Text(
            _item.title ?? strings.untitled,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: Theme.of(context).textTheme.titleMedium,
          ),
        ),
        if (_control.options != null)
          IconButton(
            key: const ValueKey('player-options'),
            tooltip: strings.playback,
            icon: const Icon(Icons.tune),
            onPressed: () => _layers.open(_optionListId),
          ),
        if (widget.chapters.isNotEmpty)
          IconButton(
            key: const ValueKey('player-chapters'),
            tooltip: strings.chapters,
            icon: const Icon(Icons.format_list_numbered),
            onPressed: () => _layers.open(_chapterListId),
          ),
        // Beside the time where there is a transport.
        if (!_control.attached) ?_fillButton(),
      ],
    ),
  );

  Widget _transport(BuildContext context, CompanionList? along) {
    final theme = Theme.of(context);
    final c = _control;
    final length = c.duration;
    final current = chapterAt(widget.chapters, c.position);
    final note = c.options?.note;
    return Padding(
      padding: const EdgeInsets.symmetric(vertical: 4),
      child: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (note != null)
            Padding(
              padding: const EdgeInsets.symmetric(horizontal: 16),
              child: Text(
                note,
                key: const ValueKey('player-note'),
                maxLines: 2,
                overflow: TextOverflow.ellipsis,
                style: theme.textTheme.bodySmall,
              ),
            ),
          if (current != null)
            Padding(
              padding: const EdgeInsets.symmetric(horizontal: 16),
              child: Text(
                widget.chapters[current].title,
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: theme.textTheme.labelLarge?.copyWith(color: theme.colorScheme.primary),
              ),
            ),
          ChapterScrubber(position: c.position, duration: length, marks: chapterMarks(widget.chapters), onSeek: c.seek),
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 8),
            child: Row(
              children: [
                IconButton(
                  tooltip: strings.back10(),
                  icon: const Icon(Icons.replay_10),
                  onPressed: () => c.seek(c.position - skipsBack),
                ),
                IconButton.filled(
                  key: const ValueKey('player-play'),
                  focusNode: _playFocus,
                  tooltip: c.playing ? strings.pause : strings.play,
                  iconSize: 32,
                  icon: Icon(c.playing ? Icons.pause_rounded : Icons.play_arrow_rounded),
                  onPressed: c.toggle,
                ),
                IconButton(
                  tooltip: strings.forward30(),
                  icon: const Icon(Icons.forward_30),
                  onPressed: () => c.seek(c.position + skipsForward),
                ),
                const SizedBox(width: 8),
                // Drawn smaller, not cut short, where the buttons leave it too little room.
                Expanded(
                  child: FittedBox(
                    fit: BoxFit.scaleDown,
                    alignment: AlignmentDirectional.centerEnd,
                    child: Text(
                      length == null ? clockText(c.position) : '${clockText(c.position)} / ${clockText(length)}',
                      maxLines: 1,
                      style: theme.textTheme.bodyMedium,
                    ),
                  ),
                ),
                const SizedBox(width: 8),
                if (along != null) ?_companion.button(context, () => _layers.open(along.id)),
                ?_fillButton(),
              ],
            ),
          ),
        ],
      ),
    );
  }
}

/// A seek bar with a tick where each chapter starts; dragged or tapped to seek.
class ChapterScrubber extends StatefulWidget {
  const ChapterScrubber({super.key, required this.position, this.duration, this.marks = const [], this.onSeek});

  final Duration position;
  final Duration? duration;
  final List<Duration> marks;
  final ValueChanged<Duration>? onSeek;

  @override
  State<ChapterScrubber> createState() => _ChapterScrubberState();
}

class _ChapterScrubberState extends State<ChapterScrubber> {
  double? _dragging;

  double get _length => (widget.duration?.inMilliseconds ?? 0).toDouble();

  void _to(double dx, double width, {bool done = false}) {
    final at = (dx / width).clamp(0.0, 1.0);
    setState(() => _dragging = done ? null : at);
    if (done || _dragging == null) widget.onSeek?.call(Duration(milliseconds: (at * _length).round()));
  }

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final length = _length;
    final at = _dragging ?? (length <= 0 ? 0.0 : (widget.position.inMilliseconds / length).clamp(0.0, 1.0));
    return LayoutBuilder(
      builder: (context, box) {
        final width = box.maxWidth - 32;
        return GestureDetector(
          key: const ValueKey('scrubber'),
          behavior: HitTestBehavior.opaque,
          onTapUp: length <= 0 ? null : (d) => _to(d.localPosition.dx - 16, width, done: true),
          onHorizontalDragUpdate: length <= 0 ? null : (d) => _to(d.localPosition.dx - 16, width),
          onHorizontalDragEnd: length <= 0 || _dragging == null
              ? null
              : (_) => _to(_dragging! * width, width, done: true),
          child: SizedBox(
            height: 48,
            width: box.maxWidth,
            child: CustomPaint(
              painter: _ScrubPainter(
                at: at,
                marks: [
                  if (length > 0)
                    for (final m in widget.marks)
                      if (m > Duration.zero) m.inMilliseconds / length,
                ],
                track: scheme.onSurface.withValues(alpha: 0.28),
                done: scheme.primary,
                tick: scheme.surface,
                dragging: _dragging != null,
              ),
            ),
          ),
        );
      },
    );
  }
}

class _ScrubPainter extends CustomPainter {
  _ScrubPainter({
    required this.at,
    required this.marks,
    required this.track,
    required this.done,
    required this.tick,
    required this.dragging,
  });

  final double at;
  final List<double> marks;
  final Color track;
  final Color done;
  final Color tick;
  final bool dragging;

  @override
  void paint(Canvas canvas, Size size) {
    const side = 16.0;
    final width = size.width - side * 2;
    final y = size.height / 2;
    final height = dragging ? 6.0 : 4.0;
    RRect bar(double from, double to) => RRect.fromLTRBR(
      side + from * width,
      y - height / 2,
      side + to * width,
      y + height / 2,
      const Radius.circular(3),
    );
    canvas
      ..drawRRect(bar(0, 1), Paint()..color = track)
      ..drawRRect(bar(0, at), Paint()..color = done);
    final gap = Paint()..color = tick;
    for (final m in marks) {
      canvas.drawRect(Rect.fromCenter(center: Offset(side + m * width, y), width: 3, height: height + 2), gap);
    }
    canvas.drawCircle(Offset(side + at * width, y), dragging ? 9 : 7, Paint()..color = done);
  }

  @override
  bool shouldRepaint(_ScrubPainter old) =>
      old.at != at || old.dragging != dragging || old.marks.length != marks.length || old.done != done;
}

/// How an item plays, as a list to pick from: as it is, smaller, or with another of its sound tracks; what plays now is
/// marked.
class PlayOptionList extends StatelessWidget {
  const PlayOptionList({super.key, required this.options, required this.onPick, this.playing});

  final PlayOptions options;
  final ValueChanged<PlayPick> onPick;

  /// The size playing now, of a player that moves between several.
  final PlaySize? playing;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final picked = options.picked;
    final sound = picked.sound ?? options.sounds.indexWhere((t) => t.isDefault).clamp(0, options.sounds.length);
    Widget heading(String text) => Padding(
      padding: const EdgeInsets.fromLTRB(16, 8, 16, 8),
      child: Text(text, style: theme.textTheme.titleMedium),
    );
    Widget row(String key, String title, bool selected, PlayPick pick, {String? subtitle, bool focused = false}) {
      final tile = ListTile(
        key: ValueKey(key),
        minTileHeight: 56,
        selected: selected,
        autofocus: focused,
        title: Text(title),
        subtitle: subtitle == null ? null : Text(subtitle),
        trailing: selected ? const Icon(Icons.check) : null,
        onTap: () => onPick(pick),
      );
      return focused ? InSight(child: tile) : tile;
    }

    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        heading(strings.quality),
        row(
          'play-automatic',
          strings.automatic,
          picked.automatic,
          PlayPick(sound: picked.sound),
          subtitle: playing == null || !picked.automatic ? null : strings.playingNow(sizeName(playing!)),
          focused: picked.automatic,
        ),
        row(
          'play-original',
          strings.asItIs,
          picked.original,
          const PlayPick(original: true),
          subtitle: strings.asItIsHint,
          focused: picked.original,
        ),
        for (final size in options.sizes.reversed)
          row(
            'play-size:${size.height}:${size.rateKbps}',
            sizeName(size),
            picked.size == size,
            PlayPick(sound: picked.sound, size: size),
            focused: picked.size == size,
          ),
        for (final height in options.heights)
          row(
            'play-height:$height',
            strings.lines(height),
            picked.height == height,
            PlayPick(sound: picked.sound, height: height),
            focused: picked.height == height,
          ),
        if (options.sounds.isNotEmpty) ...[
          heading(strings.soundTracks),
          for (final (i, track) in options.sounds.indexed)
            row(
              'play-sound:$i',
              trackLabel(track, i),
              // As it is, the player plays the default track.
              i == (picked.original ? options.sounds.indexWhere((t) => t.isDefault).clamp(0, i) : sound),
              PlayPick(sound: i, height: picked.height, size: picked.size),
            ),
        ],
      ],
    );
  }
}

/// An item's chapters as a list to pick one from, the one playing marked.
class ChapterList extends StatelessWidget {
  const ChapterList({super.key, required this.chapters, this.current, required this.onPick});

  final List<Chapter> chapters;
  final int? current;
  final ValueChanged<Chapter> onPick;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    Widget row(int i) {
      final tile = ListTile(
        key: ValueKey('chapter-row:$i'),
        minTileHeight: 56,
        selected: i == current,
        autofocus: i == current,
        leading: Text('${i + 1}', style: theme.textTheme.titleMedium),
        title: Text(chapters[i].title.isEmpty ? strings.chapterNumber(i + 1) : chapters[i].title),
        trailing: switch (chapters[i].selector.start) {
          final Duration at => Text(clockText(at)),
          null => null,
        },
        onTap: () => onPick(chapters[i]),
      );
      return i == current ? InSight(child: tile) : tile;
    }

    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(16, 8, 16, 8),
          child: Text(strings.chapters, style: theme.textTheme.titleMedium),
        ),
        for (var i = 0; i < chapters.length; i++) row(i),
      ],
    );
  }
}
