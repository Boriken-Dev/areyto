import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import 'link.dart';
import '../shell/scaffold_shell.dart';
import '../strings.dart';
import '../targets/picture.dart';
import 'artwork.dart';
import 'hiding.dart';
import 'kept_rows.dart';

/// Opens an item's menu where a long press or a secondary click was.
typedef ItemMenuAt = void Function(Item item, Offset at);

/// Width over height of a card's picture, by the card shape an item kind names; square when it names none.
double cardAspect(String? card) => switch (card) {
  'poster' => 2 / 3,
  'wide' => 16 / 9,
  'portrait' => 3 / 4,
  _ => 1.0,
};

/// One item as a card: its picture in its kind's shape, the person's progress over its foot, its title and one line
/// under it. [width] fixes its width; its height follows its shape. One out of the person's view is dimmed and marked
/// hidden; a long press or a secondary click opens its menu ([onMenu]).
class MediaCard extends StatefulWidget {
  const MediaCard({
    super.key,
    required this.item,
    required this.api,
    required this.aspect,
    this.subtitle,
    this.onOpen,
    this.onPlay,
    this.width,
    this.showText = true,
    this.onMenu,
  });

  final Item item;
  final AreytoApi api;
  final double aspect;
  final String? subtitle;
  final ValueChanged<Item>? onOpen;

  /// Opens its menu.
  final ItemMenuAt? onMenu;

  /// Plays it at once, from a button on its picture.
  final ValueChanged<Item>? onPlay;
  final double? width;
  final bool showText;

  @override
  State<MediaCard> createState() => _MediaCardState();
}

class _MediaCardState extends State<MediaCard> {
  bool _hovered = false;

  @override
  Widget build(BuildContext context) {
    final item = widget.item;
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final progress = item.progress;
    final title = item.title ?? strings.untitled;
    final picture = AspectRatio(
      key: ValueKey('card-picture:${item.ref}'),
      aspectRatio: widget.aspect,
      child: AnimatedScale(
        scale: _hovered ? 1.03 : 1,
        duration: const Duration(milliseconds: 140),
        child: DecoratedBox(
          decoration: BoxDecoration(
            borderRadius: BorderRadius.circular(10),
            boxShadow: [
              BoxShadow(color: scheme.shadow.withValues(alpha: 0.4), blurRadius: 10, offset: const Offset(0, 4)),
            ],
          ),
          child: ClipRRect(
            borderRadius: BorderRadius.circular(10),
            child: Stack(
              fit: StackFit.expand,
              children: [
                Opacity(
                  opacity: item.outOfSight ? 0.45 : 1,
                  child: ItemArt(
                    item: item,
                    api: widget.api,
                    roles: ArtUse.forAspect(widget.aspect),
                    fallback: KindTile(item: item, label: item.art.isEmpty && widget.aspect < 1 ? title : null),
                  ),
                ),
                if (item.outOfSight)
                  Positioned(left: 6, top: 6, child: HiddenMark(key: ValueKey('card-hidden:${item.ref}'))),
                if (progress != null)
                  Positioned(
                    left: 0,
                    right: 0,
                    bottom: 0,
                    child: LinearProgressIndicator(
                      key: ValueKey('card-progress:${item.ref}'),
                      value: progress,
                      minHeight: 4,
                      backgroundColor: scheme.surface.withValues(alpha: 0.6),
                    ),
                  ),
                if (widget.onPlay != null)
                  Positioned(
                    right: 6,
                    bottom: 8,
                    child: IconButton.filled(
                      key: ValueKey('card-play:${item.ref}'),
                      tooltip: strings.play,
                      iconSize: 22,
                      style: IconButton.styleFrom(
                        backgroundColor: scheme.surface.withValues(alpha: 0.8),
                        foregroundColor: scheme.onSurface,
                      ),
                      icon: const Icon(Icons.play_arrow_rounded),
                      onPressed: () => widget.onPlay!(item),
                    ),
                  ),
                if (_hovered)
                  DecoratedBox(
                    decoration: BoxDecoration(
                      border: Border.all(color: scheme.primary, width: 2),
                      borderRadius: BorderRadius.circular(10),
                    ),
                  ),
              ],
            ),
          ),
        ),
      ),
    );
    return SizedBox(
      key: ValueKey('card:${item.ref}'),
      width: widget.width,
      child: Semantics(
        button: widget.onOpen != null,
        label: item.outOfSight ? '$title, ${strings.hiddenMark}' : title,
        child: MouseRegion(
          onEnter: (_) => setState(() => _hovered = true),
          onExit: (_) => setState(() => _hovered = false),
          child: GestureDetector(
            behavior: HitTestBehavior.opaque,
            onTap: widget.onOpen == null ? null : () => widget.onOpen!(item),
            onTertiaryTapUp: widget.onOpen == null ? null : apartTap(context, item),
            onLongPressStart: widget.onMenu == null ? null : (d) => widget.onMenu!(item, d.globalPosition),
            onSecondaryTapUp: widget.onMenu == null ? null : (d) => widget.onMenu!(item, d.globalPosition),
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              mainAxisSize: MainAxisSize.min,
              children: [
                picture,
                if (widget.showText) ...[
                  const SizedBox(height: 6),
                  Text(title, maxLines: 1, overflow: TextOverflow.ellipsis, style: theme.textTheme.titleSmall),
                  if (widget.subtitle != null && widget.subtitle!.isNotEmpty)
                    Text(
                      widget.subtitle!,
                      maxLines: 1,
                      overflow: TextOverflow.ellipsis,
                      style: theme.textTheme.bodySmall?.copyWith(color: scheme.onSurfaceVariant),
                    ),
                ],
              ],
            ),
          ),
        ),
      ),
    );
  }
}

/// How many columns a grid of tall cards has across [width], by the window's [LayoutClass].
int gridColumns(LayoutClass layout, double width) {
  final (least, cardWidth) = switch (layout) {
    LayoutClass.compact => (3, 120.0),
    LayoutClass.medium => (4, 140.0),
    LayoutClass.expanded => (5, 150.0),
  };
  return (width / cardWidth).floor().clamp(least, 12);
}

/// The line under a card: its kind, and its year when it has one; a still's file format too, which tells apart the
/// files of one shot.
String cardSubtitle(Item item, Catalog catalog) {
  final year = item.valueOf('year');
  final kind = catalog.kindOf(item)?.title ?? item.itemKind;
  final format = showsStill(item) ? item.format!.split('/').last.toUpperCase() : '';
  return [if (year.isNotEmpty) year, kind, if (format.isNotEmpty) format].join(' · ');
}

/// The items as cards across the width given, wrapping, each in its kind's shape: a column holds a tall or square
/// card, a wide card spans two. It does not scroll by itself.
class CardWrap extends StatelessWidget {
  const CardWrap({super.key, required this.items, required this.catalog, required this.api, this.onOpen, this.onPlay});

  final List<Item> items;
  final Catalog catalog;
  final AreytoApi api;
  final ValueChanged<Item>? onOpen;
  final ValueChanged<Item>? onPlay;

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, box) {
      final columns = gridColumns(LayoutClass.at(context), box.maxWidth);
      final column = (box.maxWidth - CardView.gap * (columns - 1)) / columns;
      return Wrap(
        spacing: CardView.gap,
        runSpacing: 18,
        children: [
          for (final item in items)
            CardView.card(
              item,
              catalog,
              api,
              column,
              columns,
              onOpen: onOpen,
              // A still opens to be seen and a container to be browsed: neither has a play of its own.
              onPlay: showsStill(item) || item.shape.structure == 'container' ? null : onPlay,
            ),
        ],
      );
    },
  );
}

/// The rows cards of these [spans] fill in a grid of [columns], in order, each the first card and the one after its
/// last: a card that does not fit in what is left of a row begins the next.
List<(int, int)> cardRows(List<int> spans, int columns) {
  final rows = <(int, int)>[];
  var first = 0, used = 0;
  for (final (i, span) in spans.indexed) {
    if (i > first && used + span > columns) {
      rows.add((first, i));
      first = i;
      used = 0;
    }
    used += span;
  }
  if (first < spans.length) rows.add((first, spans.length));
  return rows;
}

/// The items as a grid of cards, each in its kind's shape. A column holds a tall or square card; a wide card spans two.
/// The item at its top stays there when the width or the number of columns changes.
class CardView extends StatelessWidget {
  const CardView({
    super.key,
    required this.items,
    required this.catalog,
    required this.api,
    this.onOpen,
    this.padding = const EdgeInsets.all(16),
    this.footer,
    this.controller,
    this.onMenu,
    this.question,
  });

  /// What [items] answer: another one is shown from the top.
  final Object? question;

  final List<Item> items;
  final Catalog catalog;
  final AreytoApi api;
  final ValueChanged<Item>? onOpen;
  final ItemMenuAt? onMenu;
  final EdgeInsets padding;

  /// What follows the last card: the next page loading.
  final Widget? footer;

  final ScrollController? controller;

  static const double gap = 12;

  @override
  Widget build(BuildContext context) {
    if (items.isEmpty) return Center(child: Text(strings.empty));
    return LayoutBuilder(
      builder: (context, box) {
        final inner = box.maxWidth - padding.horizontal;
        final columns = gridColumns(LayoutClass.at(context), inner);
        final column = (inner - gap * (columns - 1)) / columns;
        final bottom = MediaQuery.paddingOf(context).bottom;
        final rows = cardRows([for (final item in items) spanOf(item, catalog, columns)], columns);
        return KeptRows(
          controller: controller,
          padding: padding.copyWith(bottom: padding.bottom + bottom),
          ids: [for (final item in items) item.ref],
          starts: [for (final (first, _) in rows) first],
          shape: (inner, columns, MediaQuery.textScalerOf(context)),
          height: box.maxHeight,
          // No picture is wider than twice its height.
          lowest: column / 2,
          question: question,
          footer: footer,
          row: (context, at) {
            final (first, end) = rows[at];
            return Padding(
              padding: EdgeInsets.only(bottom: at == rows.length - 1 ? 0 : 18),
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                spacing: gap,
                children: [
                  for (final item in items.getRange(first, end))
                    card(item, catalog, api, column, columns, onOpen: onOpen, onMenu: onMenu),
                ],
              ),
            );
          },
        );
      },
    );
  }

  /// How many columns [item]'s card takes: two when its shape is wide and there are more than one.
  static int spanOf(Item item, Catalog catalog, int columns) =>
      cardAspect(catalog.kindOf(item)?.card) > 1.2 && columns > 1 ? 2 : 1;

  /// One item's card, [column] wide or two columns when its shape is wide.
  static Widget card(
    Item item,
    Catalog catalog,
    AreytoApi api,
    double column,
    int columns, {
    ValueChanged<Item>? onOpen,
    ValueChanged<Item>? onPlay,
    ItemMenuAt? onMenu,
  }) {
    final aspect = cardAspect(catalog.kindOf(item)?.card);
    final span = spanOf(item, catalog, columns);
    return MediaCard(
      item: item,
      api: api,
      aspect: aspect,
      width: column * span + gap * (span - 1),
      subtitle: cardSubtitle(item, catalog),
      onOpen: onOpen,
      onPlay: onPlay,
      onMenu: onMenu,
    );
  }
}

/// A grid of card-shaped placeholders, shown while a page of items loads.
class CardGridSkeleton extends StatelessWidget {
  const CardGridSkeleton({super.key, this.aspect = 2 / 3, this.count = 12, this.padding = const EdgeInsets.all(16)});

  final double aspect;
  final int count;
  final EdgeInsets padding;

  @override
  Widget build(BuildContext context) => LayoutBuilder(
    builder: (context, box) {
      final inner = box.maxWidth - padding.horizontal;
      final columns = gridColumns(LayoutClass.at(context), inner);
      final column = (inner - CardView.gap * (columns - 1)) / columns;
      return SingleChildScrollView(
        physics: const NeverScrollableScrollPhysics(),
        padding: padding,
        child: Wrap(
          spacing: CardView.gap,
          runSpacing: 18,
          children: [
            for (var i = 0; i < count; i++)
              SizedBox(
                width: column,
                child: CardSkeleton(aspect: aspect),
              ),
          ],
        ),
      );
    },
  );
}
