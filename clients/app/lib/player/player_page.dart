import 'dart:async';

import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../strings.dart';
import '../targets/registry.dart';
import '../views/artwork.dart';
import 'control.dart';
import 'transport.dart';

/// [item] as the player should open it at [chapter]: its person's place moved to the chapter's start, a time or a
/// unit; as it is when the chapter is neither.
Item atChapter(Item item, Chapter chapter) {
  final state = item.state ?? const UserState();
  final start = chapter.selector.start;
  if (start != null) return item.listed(state: state.at(positionMs: start.inMilliseconds));
  final unit = chapter.selector.firstUnit;
  if (unit != null) return item.listed(state: state.at(unit: unit));
  return item;
}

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

/// Plays an item over the whole window: what plays it edge to edge, and the page's controls over it, which hide while
/// it plays and come back on a tap. A stream the app's controls drive has a scrubber with the chapters marked on it.
class PlayerPage extends StatefulWidget {
  const PlayerPage({
    super.key,
    required this.item,
    required this.api,
    required this.registry,
    this.chapters = const [],
    this.hideAfter = const Duration(seconds: 3),
  });

  final Item item;
  final AreytoApi api;
  final TargetRegistry registry;
  final List<Chapter> chapters;

  /// How long the controls stay after a tap while the item plays.
  final Duration hideAfter;

  @override
  State<PlayerPage> createState() => _PlayerPageState();
}

class _PlayerPageState extends State<PlayerPage> {
  final MediaControl _control = MediaControl();
  late Item _item = widget.item;
  int _opened = 0;
  bool _shown = true;
  Timer? _hide;

  /// What plays the item, made once per opening: built again, a browser's player would be a new element.
  late Widget _player = _makePlayer();

  Widget _makePlayer() => MediaControlScope(
    control: _control,
    child: SafeArea(
      child: ItemPlayer(key: ValueKey('player:$_opened'), item: _item, registry: widget.registry, api: widget.api),
    ),
  );

  @override
  void initState() {
    super.initState();
    SystemChrome.setEnabledSystemUIMode(SystemUiMode.immersiveSticky);
    _soon();
  }

  @override
  void dispose() {
    _hide?.cancel();
    _control.dispose();
    SystemChrome.setEnabledSystemUIMode(SystemUiMode.edgeToEdge);
    super.dispose();
  }

  /// Hides the controls after a while, unless something is paused.
  void _soon() {
    _hide?.cancel();
    _hide = Timer(widget.hideAfter, () {
      if (mounted && (_control.playing || !_control.attached)) setState(() => _shown = false);
    });
  }

  void _tap() {
    setState(() => _shown = !_shown);
    if (_shown) _soon();
  }

  void _touched() {
    if (!_shown) setState(() => _shown = true);
    _soon();
  }

  /// Moves to [chapter]: a seek when the controls drive a stream, else the item opened again at its start.
  void _jump(Chapter chapter) {
    final start = chapter.selector.start;
    if (start != null && _control.attached) {
      _control.seek(start);
    } else {
      setState(() {
        _item = atChapter(_item, chapter);
        _opened++;
        _player = _makePlayer();
      });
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

  @override
  Widget build(BuildContext context) => ListenableBuilder(listenable: _control, builder: _page, child: _player);

  Widget _page(BuildContext context, Widget? player) {
    final theme = Theme.of(context);
    final item = _item;
    final drives = _control.attached;
    final sound = (item.format ?? '').toLowerCase().startsWith('audio/');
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
                child: AspectRatio(
                  aspectRatio: 1,
                  child: ClipRRect(
                    borderRadius: BorderRadius.circular(16),
                    child: ItemArt(item: item, api: widget.api, roles: ArtUse.square, iconSize: 96),
                  ),
                ),
              ),
            ),
          ?player,
          // Over a stream the page's controls drive, any tap shows or hides them; the reader and the still view take
          // their own taps.
          if (drives)
            Positioned.fill(
              child: GestureDetector(
                key: const ValueKey('player-surface'),
                behavior: HitTestBehavior.translucent,
                onTap: _tap,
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
                          if (widget.chapters.isNotEmpty)
                            IconButton(
                              key: const ValueKey('player-chapters'),
                              tooltip: strings.chapters,
                              icon: const Icon(Icons.format_list_numbered),
                              onPressed: _chapterList,
                            ),
                        ],
                      ),
                    ),
                  ),
                  if (drives)
                    Positioned(left: 0, right: 0, bottom: 0, child: _Shade(top: false, child: _transport(theme))),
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
    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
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
                  c.seek(c.position - const Duration(seconds: 10));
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
                  c.seek(c.position + const Duration(seconds: 30));
                  _touched();
                },
              ),
              const Spacer(),
              Text(
                length == null ? clockText(c.position) : '${clockText(c.position)} / ${clockText(length)}',
                style: theme.textTheme.bodyMedium,
              ),
              const SizedBox(width: 8),
            ],
          ),
        ),
      ],
    );
  }
}

/// A dark fade behind the controls at the top or the foot, inside the window's safe area.
class _Shade extends StatelessWidget {
  const _Shade({required this.top, required this.child});

  final bool top;
  final Widget child;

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
      child: Padding(
        padding: EdgeInsets.only(top: top ? 4 : 24, bottom: top ? 24 : 4),
        child: child,
      ),
    ),
  );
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
