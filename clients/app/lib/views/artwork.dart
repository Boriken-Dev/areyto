import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../theme.dart';
import 'icon.dart';

/// Which of an item's pictures a place wants, most wanted first.
abstract final class ArtUse {
  /// A tall card: the poster, else the cover.
  static const List<String> tall = ['poster', 'cover', 'thumb', 'still', 'backdrop'];

  /// A square card: the cover first.
  static const List<String> square = ['cover', 'poster', 'thumb', 'still', 'backdrop'];

  /// A wide card: a frame of it (a catalog's still, else one taken from the file), else the backdrop.
  static const List<String> wide = ['still', 'thumb', 'backdrop', 'poster', 'cover'];

  /// The picture behind a page's or the home's title.
  static const List<String> backdrop = ['backdrop', 'still', 'thumb', 'poster', 'cover'];

  /// The roles a card of [aspect] (width over height) wants.
  static List<String> forAspect(double aspect) => aspect > 1.2
      ? wide
      : aspect > 0.9
      ? square
      : tall;
}

/// The sizes pictures are asked at, so a picture drawn a little larger or smaller is the same request and the same
/// cached image.
const List<int> artEdges = [256, 512, 1024, 2048];

/// The smallest of [artEdges] that covers [pixels], the largest when none does.
int artEdgeFor(double pixels) => artEdges.firstWhere((e) => e >= pixels, orElse: () => artEdges.last);

/// One of an item's pictures, the first of [roles] it has, filling its box; when it has none, or it fails to load,
/// [fallback], else a tinted box with the item's symbol.
class ItemArt extends StatelessWidget {
  const ItemArt({
    super.key,
    required this.item,
    required this.api,
    required this.roles,
    this.fit = BoxFit.cover,
    this.alignment = Alignment.center,
    this.fallback,
    this.iconSize = 40,
  });

  final Item item;
  final AreytoApi api;
  final List<String> roles;
  final BoxFit fit;
  final Alignment alignment;
  final Widget? fallback;
  final double iconSize;

  @override
  Widget build(BuildContext context) {
    final role = item.artIn(roles);
    final none = fallback ?? KindTile(item: item, iconSize: iconSize);
    if (role == null) return none;
    return LayoutBuilder(
      builder: (context, box) {
        final ratio = MediaQuery.maybeDevicePixelRatioOf(context) ?? 1;
        final longer = (box.hasBoundedWidth ? box.maxWidth : 0.0) > (box.hasBoundedHeight ? box.maxHeight : 0.0)
            ? box.maxWidth
            : box.maxHeight;
        final edge = artEdgeFor((longer.isFinite ? longer : 512) * ratio);
        return Stack(
          fit: StackFit.expand,
          children: [
            none,
            Image.network(
              api.artworkUrl(item.ref, role, edge: edge),
              key: ValueKey('art:${item.ref}:$role'),
              headers: api.headers,
              fit: fit,
              alignment: alignment,
              gaplessPlayback: true,
              frameBuilder: (context, child, frame, sync) => sync
                  ? child
                  : AnimatedOpacity(
                      opacity: frame == null ? 0 : 1,
                      duration: const Duration(milliseconds: 220),
                      curve: Curves.easeOut,
                      child: child,
                    ),
              errorBuilder: (_, _, _) => const SizedBox.shrink(),
            ),
          ],
        );
      },
    );
  }
}

/// Runs what it is given one after another, each once the one before has ended or taken [atMost].
class OneByOne {
  OneByOne({this.atMost = const Duration(seconds: 30)});

  final Duration atMost;
  Future<void> _last = Future.value();

  Future<void> run(Future<void> Function() work) => _last = _last.then((_) async {
    try {
      await work().timeout(atMost);
    } on Object {
      // Whoever gave it knows; the next one's turn comes all the same.
    }
  });
}

/// The pictures of chapters are asked for one at a time: the node makes each when it is first asked for, and a browser
/// has only so many connections to it, which what plays needs too.
final OneByOne _chapterArt = OneByOne();

/// The picture of the chapter of [item] at [place], filling its box once it comes; [fallback] until then, and when none
/// does.
class ChapterArt extends StatefulWidget {
  const ChapterArt({super.key, required this.item, required this.api, required this.place, required this.fallback});

  final Item item;
  final AreytoApi api;
  final int place;
  final Widget fallback;

  @override
  State<ChapterArt> createState() => _ChapterArtState();
}

class _ChapterArtState extends State<ChapterArt> {
  late final ImageProvider _picture = NetworkImage(
    widget.api.chapterArtUrl(widget.item.ref, widget.place),
    headers: widget.api.headers,
  );
  bool _there = false;

  @override
  void initState() {
    super.initState();
    unawaited(_chapterArt.run(_fetch));
  }

  Future<void> _fetch() async {
    // Scrolled past before its turn came.
    if (!mounted) return;
    var failed = false;
    await precacheImage(_picture, context, onError: (_, _) => failed = true);
    if (mounted && !failed) setState(() => _there = true);
  }

  @override
  Widget build(BuildContext context) => AnimatedSwitcher(
    duration: const Duration(milliseconds: 220),
    layoutBuilder: (now, before) => Stack(fit: StackFit.expand, children: [...before, ?now]),
    child: _there
        ? Image(
            key: ValueKey('chapter-art:${widget.item.ref}:${widget.place}'),
            image: _picture,
            fit: BoxFit.cover,
            gaplessPlayback: true,
            errorBuilder: (_, _, _) => widget.fallback,
          )
        : widget.fallback,
  );
}

/// A card's face when the item has no picture: a tint chosen by its kind and its symbol, and its [label] when given.
class KindTile extends StatelessWidget {
  const KindTile({super.key, required this.item, this.iconSize = 40, this.label});

  final Item item;
  final double iconSize;
  final String? label;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    final tint = tintFor(scheme, '${item.contentType}/${item.itemKind}');
    return DecoratedBox(
      key: ValueKey('kind-tile:${item.ref}'),
      decoration: BoxDecoration(
        gradient: LinearGradient(
          begin: Alignment.topLeft,
          end: Alignment.bottomRight,
          colors: [Color.lerp(tint, scheme.surface, 0.35)!, Color.lerp(tint, scheme.surface, 0.8)!],
        ),
      ),
      child: Stack(
        children: [
          Center(
            child: IconTheme(
              data: IconThemeData(color: scheme.onSurface.withValues(alpha: 0.55)),
              child: ItemIcon(
                icon: IconRef(symbol: item.icon.symbol),
                size: iconSize,
              ),
            ),
          ),
          if (label != null)
            Positioned(
              left: 10,
              right: 10,
              bottom: 10,
              child: Text(
                label!,
                maxLines: 3,
                overflow: TextOverflow.ellipsis,
                style: Theme.of(context).textTheme.titleSmall?.copyWith(color: scheme.onSurface),
              ),
            ),
        ],
      ),
    );
  }
}

/// Where a card will be while a page loads: its shape, with no picture or words yet.
class CardSkeleton extends StatelessWidget {
  const CardSkeleton({super.key, required this.aspect, this.lines = 2});

  final double aspect;
  final int lines;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    Widget bar(double widthFactor) => FractionallySizedBox(
      widthFactor: widthFactor,
      alignment: Alignment.centerLeft,
      child: Container(
        height: 10,
        margin: const EdgeInsets.only(top: 8),
        decoration: BoxDecoration(color: scheme.surfaceContainerHigh, borderRadius: BorderRadius.circular(4)),
      ),
    );
    return Column(
      key: const ValueKey('card-skeleton'),
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        AspectRatio(
          aspectRatio: aspect,
          child: DecoratedBox(
            decoration: BoxDecoration(color: scheme.surfaceContainer, borderRadius: BorderRadius.circular(10)),
          ),
        ),
        if (lines > 0) bar(0.8),
        if (lines > 1) bar(0.5),
      ],
    );
  }
}
