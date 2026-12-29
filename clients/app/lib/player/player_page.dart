import 'dart:async';

import 'package:caney/caney.dart' show PlayingInfo, PlayingPicture, WindowFullscreen;
import 'package:flutter/rendering.dart' show RenderProxyBox;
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
import 'outside.dart';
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

/// Plays an item over the whole window: what plays it edge to edge, and the page's bars over it. A tap in the middle
/// shows or hides the bars over anything; over a moving picture that plays they also hide by themselves. A stream the
/// app's controls drive has a scrubber with the chapters marked on it, and beside the full screen button that of what
/// goes along with it ([accompany]). A still opened from a [set] steps through the set's stills.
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

  /// How long the bars stay after a tap while a moving picture plays.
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
  bool _shown = true;
  Timer? _hide;
  WindowFullscreen? _fullscreen;

  /// Whether this page asked for the full screen, and so gives it back when it goes.
  bool _filled = false;

  late final LayoutStore _layout = widget.layout ?? LayoutStore.lasting();

  /// How high the bars at the foot stand, and how much of the picture's space they lie over now.
  double _bars = 0;
  final ValueNotifier<double> _covered = ValueNotifier(0);

  /// What goes along with the item open, and where the keyboard goes for its keys.
  late Companion _companion;
  final FocusNode _keys = FocusNode(skipTraversal: true);
  bool _keyed = false;

  /// What plays the item, made once per opening: built again, a browser's player would be a new element.
  late Widget _player = _makePlayer();

  Widget _makePlayer() => MediaControlScope(
    control: _control,
    child: StillSetScope(
      onNext: _step(1),
      onPrevious: _step(-1),
      child: SafeArea(
        child: ItemPlayer(key: ValueKey('player:$_opened'), item: _item, registry: widget.registry, api: widget.api),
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
    _keyed = false;
    _companion = widget.accompany(item: _item, api: widget.api, control: _control, covered: _covered, layout: _layout)
      ..addListener(_takeKeys);
    _control.over = _companion.overlay;
  }

  /// Takes the keyboard, once, when what goes along has keys to answer.
  void _takeKeys() {
    if (_keyed || _companion.keys.isEmpty) return;
    _keyed = true;
    _keys.requestFocus();
  }

  /// Tells how much of the picture's space the bars at the foot lie over.
  void _cover() => _covered.value = _shown && _control.attached ? _bars : 0;

  void _show(bool shown) {
    setState(() => _shown = shown);
    _cover();
  }

  void _measured(double height) {
    if (!mounted) return;
    _bars = height;
    _cover();
  }

  /// Whether a picture moves under the bars: a stream the page drives, playing, that is not sound alone.
  bool get _moving => _control.attached && _control.playing && !_sound;

  bool get _sound => (_item.format ?? '').toLowerCase().startsWith('audio/');

  /// Starts the bars' timer when a picture starts moving under them.
  void _changed() {
    if (_shown && _moving && _hide == null) _soon();
    // With nothing to tap to bring them back, the bars stay over the words that say why nothing plays.
    if (!_shown && _control.stopped) setState(() => _shown = true);
    _cover();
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
    _accompany();
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _fullscreen = widget.fullscreenOf(context);
  }

  @override
  void dispose() {
    _hide?.cancel();
    if (_filled) _fullscreen?.request(false);
    _outside.dispose();
    _companion.dispose();
    _control
      ..removeListener(_changed)
      ..dispose();
    _covered.dispose();
    _keys.dispose();
    if (widget.layout == null) _layout.dispose();
    SystemChrome.setEnabledSystemUIMode(SystemUiMode.edgeToEdge);
    super.dispose();
  }

  /// Hides the bars after a while, only over a moving picture.
  void _soon() {
    _hide?.cancel();
    _hide = Timer(widget.hideAfter, () {
      _hide = null;
      if (mounted && _moving) _show(false);
    });
  }

  void _tap() {
    _show(!_shown);
    if (_shown) _soon();
  }

  void _touched() {
    if (!_shown) _show(true);
    _soon();
  }

  /// Fills the screen or gives it back. A browser grants it only straight from the click.
  void _fill(WindowFullscreen window) {
    _filled = !window.value;
    window.request(_filled);
    _touched();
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
    _touched();
  }

  Future<void> _chapterList() async {
    final picked = await showModalBottomSheet<Chapter>(
      context: context,
      useSafeArea: true,
      isScrollControlled: true,
      builder: (sheet) => ChapterList(
        chapters: widget.chapters,
        current: chapterAt(widget.chapters, _control.position),
        onPick: (c) => Navigator.of(sheet).pop(c),
      ),
    );
    if (picked != null) _jump(picked);
  }

  Future<void> _optionList() async {
    final options = _control.options;
    if (options == null) return;
    final picked = await showModalBottomSheet<PlayPick>(
      context: context,
      useSafeArea: true,
      isScrollControlled: true,
      // The size playing may change while the list is open.
      builder: (sheet) => ListenableBuilder(
        listenable: _control,
        builder: (_, _) =>
            PlayOptionList(options: options, playing: _control.size, onPick: (p) => Navigator.of(sheet).pop(p)),
      ),
    );
    if (picked != null) options.onPick(picked);
    if (mounted) _touched();
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: Listenable.merge([_control, _companion]),
    builder: (context, player) => CallbackShortcuts(
      bindings: _companion.keys,
      child: Focus(focusNode: _keys, child: _page(context, player)),
    ),
    child: _player,
  );

  Widget _page(BuildContext context, Widget? player) {
    final theme = Theme.of(context);
    final item = _item;
    final drives = _control.attached;
    final sound = _sound;
    return Scaffold(
      backgroundColor: Colors.black,
      body: Stack(
        fit: StackFit.expand,
        children: [
          if (sound)
            Center(
              child: FractionallySizedBox(
                widthFactor: 0.6,
                heightFactor: 0.6,
                child: Center(
                  child: AspectRatio(
                    key: const ValueKey('sound-picture'),
                    aspectRatio: 1,
                    child: ClipRRect(
                      borderRadius: BorderRadius.circular(16),
                      child: ItemArt(item: item, api: widget.api, roles: ArtUse.square, iconSize: 96),
                    ),
                  ),
                ),
              ),
            ),
          ?player,
          // Over a stream the page's controls drive, any tap shows or hides the bars; over the reader and the still
          // view, whose edges and corners hold their own buttons, a tap in the middle does. Words with a button take
          // their own taps.
          if (_control.stopped)
            const SizedBox()
          else if (drives)
            Positioned.fill(
              child: GestureDetector(
                key: const ValueKey('player-surface'),
                behavior: HitTestBehavior.translucent,
                onTap: _tap,
              ),
            )
          else
            Positioned.fill(
              child: FractionallySizedBox(
                widthFactor: 0.5,
                heightFactor: 0.6,
                child: GestureDetector(
                  key: const ValueKey('player-surface'),
                  behavior: HitTestBehavior.translucent,
                  onTap: _tap,
                ),
              ),
            ),
          IgnorePointer(
            ignoring: !_shown,
            child: AnimatedOpacity(
              key: const ValueKey('player-controls'),
              opacity: _shown ? 1 : 0,
              duration: const Duration(milliseconds: 200),
              child: Stack(
                children: [
                  Positioned(
                    left: 0,
                    right: 0,
                    top: 0,
                    child: _Shade(
                      top: true,
                      child: Row(
                        children: [
                          IconButton(
                            tooltip: strings.back,
                            icon: const Icon(Icons.arrow_back),
                            onPressed: () => Navigator.of(context).maybePop(),
                          ),
                          Expanded(
                            child: Text(
                              item.title ?? strings.untitled,
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                              style: theme.textTheme.titleMedium,
                            ),
                          ),
                          if (_control.options != null)
                            IconButton(
                              key: const ValueKey('player-options'),
                              tooltip: strings.playback,
                              icon: const Icon(Icons.tune),
                              onPressed: _optionList,
                            ),
                          if (widget.chapters.isNotEmpty)
                            IconButton(
                              key: const ValueKey('player-chapters'),
                              tooltip: strings.chapters,
                              icon: const Icon(Icons.format_list_numbered),
                              onPressed: _chapterList,
                            ),
                          // Beside the time where there is a transport.
                          if (!drives) ?_fillButton(),
                        ],
                      ),
                    ),
                  ),
                  if (drives)
                    Positioned(
                      left: 0,
                      right: 0,
                      bottom: 0,
                      child: _Shade(top: false, onHeight: _measured, child: _transport(theme)),
                    ),
                ],
              ),
            ),
          ),
        ],
      ),
    );
  }

  Widget _transport(ThemeData theme) {
    final c = _control;
    final length = c.duration;
    final current = chapterAt(widget.chapters, c.position);
    final note = c.options?.note;
    return Column(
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
        ChapterScrubber(
          position: c.position,
          duration: length,
          marks: chapterMarks(widget.chapters),
          onSeek: (to) {
            c.seek(to);
            _touched();
          },
        ),
        Padding(
          padding: const EdgeInsets.symmetric(horizontal: 8),
          child: Row(
            children: [
              IconButton(
                tooltip: strings.back10(),
                icon: const Icon(Icons.replay_10),
                onPressed: () {
                  c.seek(c.position - skipsBack);
                  _touched();
                },
              ),
              IconButton.filled(
                key: const ValueKey('player-play'),
                tooltip: c.playing ? strings.pause : strings.play,
                iconSize: 32,
                icon: Icon(c.playing ? Icons.pause_rounded : Icons.play_arrow_rounded),
                onPressed: () {
                  c.toggle();
                  _touched();
                },
              ),
              IconButton(
                tooltip: strings.forward30(),
                icon: const Icon(Icons.forward_30),
                onPressed: () {
                  c.seek(c.position + skipsForward);
                  _touched();
                },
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
              ?_companion.button(context, _touched),
              ?_fillButton(),
            ],
          ),
        ),
      ],
    );
  }
}

/// A dark fade behind the controls at the top or the foot, inside the window's safe area.
class _Shade extends StatelessWidget {
  const _Shade({required this.top, required this.child, this.onHeight});

  final bool top;
  final Widget child;

  /// Told how high what is shaded stands inside the safe area, after each layout that changes it.
  final ValueChanged<double>? onHeight;

  @override
  Widget build(BuildContext context) => DecoratedBox(
    decoration: BoxDecoration(
      gradient: LinearGradient(
        begin: top ? Alignment.topCenter : Alignment.bottomCenter,
        end: top ? Alignment.bottomCenter : Alignment.topCenter,
        colors: [Colors.black.withValues(alpha: 0.75), Colors.black.withValues(alpha: 0)],
      ),
    ),
    child: SafeArea(
      top: top,
      bottom: !top,
      child: _Measured(
        onHeight: onHeight,
        child: Padding(
          padding: EdgeInsets.only(top: top ? 4 : 24, bottom: top ? 24 : 4),
          child: child,
        ),
      ),
    ),
  );
}

/// Tells [onHeight] how high its child is, after the frame, whenever that changes.
class _Measured extends SingleChildRenderObjectWidget {
  const _Measured({this.onHeight, required super.child});

  final ValueChanged<double>? onHeight;

  @override
  RenderObject createRenderObject(BuildContext context) => _RenderMeasured(onHeight);

  @override
  void updateRenderObject(BuildContext context, _RenderMeasured renderObject) => renderObject.onHeight = onHeight;
}

class _RenderMeasured extends RenderProxyBox {
  _RenderMeasured(this.onHeight);

  ValueChanged<double>? onHeight;
  double? _told;

  @override
  void performLayout() {
    super.performLayout();
    final height = size.height;
    if (height == _told) return;
    _told = height;
    WidgetsBinding.instance.addPostFrameCallback((_) => onHeight?.call(height));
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
    Widget row(String key, String title, bool selected, PlayPick pick, {String? subtitle}) => ListTile(
      key: ValueKey(key),
      minTileHeight: 56,
      selected: selected,
      title: Text(title),
      subtitle: subtitle == null ? null : Text(subtitle),
      trailing: selected ? const Icon(Icons.check) : null,
      onTap: () => onPick(pick),
    );
    return ListView(
      shrinkWrap: true,
      children: [
        heading(strings.quality),
        row(
          'play-automatic',
          strings.automatic,
          picked.automatic,
          PlayPick(sound: picked.sound),
          subtitle: playing == null || !picked.automatic ? null : strings.playingNow(sizeName(playing!)),
        ),
        row(
          'play-original',
          strings.asItIs,
          picked.original,
          const PlayPick(original: true),
          subtitle: strings.asItIsHint,
        ),
        for (final size in options.sizes.reversed)
          row(
            'play-size:${size.height}:${size.rateKbps}',
            sizeName(size),
            picked.size == size,
            PlayPick(sound: picked.sound, size: size),
          ),
        for (final height in options.heights)
          row(
            'play-height:$height',
            strings.lines(height),
            picked.height == height,
            PlayPick(sound: picked.sound, height: height),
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
    return ListView(
      shrinkWrap: true,
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(16, 0, 16, 8),
          child: Text(strings.chapters, style: theme.textTheme.titleMedium),
        ),
        for (var i = 0; i < chapters.length; i++)
          ListTile(
            key: ValueKey('chapter-row:$i'),
            minTileHeight: 56,
            selected: i == current,
            leading: Text('${i + 1}', style: theme.textTheme.titleMedium),
            title: Text(chapters[i].title.isEmpty ? strings.chapterNumber(i + 1) : chapters[i].title),
            trailing: switch (chapters[i].selector.start) {
              final Duration at => Text(clockText(at)),
              null => null,
            },
            onTap: () => onPick(chapters[i]),
          ),
      ],
    );
  }
}
