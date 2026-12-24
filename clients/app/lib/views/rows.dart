import 'dart:ui' show ImageFilter;

import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../shell/scaffold_shell.dart';
import '../strings.dart';
import '../theme.dart';
import 'artwork.dart';
import 'card.dart';

/// The card shape most of [items] have, so a row's cards line up; tall when the kinds name none.
double rowAspect(List<Item> items, Catalog catalog) {
  final counts = <double, int>{};
  for (final i in items) {
    final a = cardAspect(catalog.kindOf(i)?.card);
    counts[a] = (counts[a] ?? 0) + 1;
  }
  if (counts.isEmpty) return 2 / 3;
  return counts.entries.reduce((a, b) => b.value > a.value ? b : a).key;
}

/// How many cards of [aspect] a row shows across, by the window's class: never a whole number, so the next card
/// shows in part and says the row goes on.
double cardsAcross(LayoutClass layout, double aspect, double width) {
  final wide = aspect > 1.2;
  final across = switch (layout) {
    LayoutClass.compact => wide ? 1.35 : 2.6,
    LayoutClass.medium => wide ? 2.4 : 4.4,
    LayoutClass.expanded => wide ? (width / 380).floorToDouble() + 0.35 : (width / 190).floorToDouble() + 0.35,
  };
  return across;
}

/// A titled row of cards that scrolls sideways.
class MediaRow extends StatelessWidget {
  const MediaRow({
    super.key,
    required this.title,
    required this.items,
    required this.catalog,
    required this.api,
    this.onOpen,
    this.onSeeAll,
    this.aspect,
  });

  final String title;
  final List<Item> items;
  final Catalog catalog;
  final AreytoApi api;
  final ValueChanged<Item>? onOpen;
  final VoidCallback? onSeeAll;

  /// The cards' shape; the one most items have when unset.
  final double? aspect;

  static const double gap = 12;

  @override
  Widget build(BuildContext context) {
    final aspect = this.aspect ?? rowAspect(items, catalog);
    return _RowFrame(
      title: title,
      onSeeAll: onSeeAll,
      aspect: aspect,
      builder: (width) => ListView.separated(
        scrollDirection: Axis.horizontal,
        padding: const EdgeInsets.symmetric(horizontal: 16),
        itemCount: items.length,
        separatorBuilder: (_, _) => const SizedBox(width: gap),
        itemBuilder: (context, i) => MediaCard(
          item: items[i],
          api: api,
          aspect: aspect,
          width: width,
          subtitle: cardSubtitle(items[i], catalog),
          onOpen: onOpen,
        ),
      ),
    );
  }
}

/// A row's placeholders while it loads, its [title] when known, the size of the row to come.
class RowSkeleton extends StatelessWidget {
  const RowSkeleton({super.key, this.aspect = 2 / 3, this.title});

  final double aspect;
  final String? title;

  @override
  Widget build(BuildContext context) => _RowFrame(
    title: title,
    aspect: aspect,
    builder: (width) => ListView.separated(
      scrollDirection: Axis.horizontal,
      physics: const NeverScrollableScrollPhysics(),
      padding: const EdgeInsets.symmetric(horizontal: 16),
      itemCount: 8,
      separatorBuilder: (_, _) => const SizedBox(width: MediaRow.gap),
      itemBuilder: (_, _) => SizedBox(
        width: width,
        child: CardSkeleton(aspect: aspect),
      ),
    ),
  );
}

/// A row's title and its sideways list, sized so the cards across are [cardsAcross] of the width.
class _RowFrame extends StatelessWidget {
  const _RowFrame({required this.title, required this.aspect, required this.builder, this.onSeeAll});

  final String? title;
  final double aspect;
  final Widget Function(double cardWidth) builder;
  final VoidCallback? onSeeAll;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    return LayoutBuilder(
      builder: (context, box) {
        final across = cardsAcross(LayoutClass.at(context), aspect, box.maxWidth);
        final width = (box.maxWidth - 16 - MediaRow.gap * across.floor()) / across;
        // The picture, then two lines of text under it.
        final height = width / aspect + 50;
        return Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            Padding(
              padding: const EdgeInsets.fromLTRB(16, 20, 8, 8),
              // One height whether a title, its place, or a button beside it, so a row that comes takes no more room.
              child: SizedBox(
                height: 40,
                child: title == null
                    ? Align(
                        alignment: Alignment.centerLeft,
                        child: Container(
                          width: 140,
                          height: 18,
                          decoration: BoxDecoration(
                            color: theme.colorScheme.surfaceContainer,
                            borderRadius: BorderRadius.circular(4),
                          ),
                        ),
                      )
                    : Row(
                        children: [
                          Expanded(
                            child: Text(
                              title!,
                              style: theme.textTheme.titleLarge,
                              maxLines: 1,
                              overflow: TextOverflow.ellipsis,
                            ),
                          ),
                          if (onSeeAll != null) TextButton(onPressed: onSeeAll, child: Text(strings.seeAll)),
                        ],
                      ),
              ),
            ),
            SizedBox(height: height, child: builder(width)),
          ],
        );
      },
    );
  }
}

/// The height of the home's or an item page's picture across a window of [size].
double heroHeight(Size size, LayoutClass layout) => switch (layout) {
  LayoutClass.compact => (size.width * 1.3).clamp(360.0, size.height * 0.72),
  _ => (size.height * 0.62).clamp(340.0, 640.0),
};

/// The top of the home: one item's picture edge to edge, its title, what it is, and Play and More.
class HomeHero extends StatelessWidget {
  const HomeHero({
    super.key,
    required this.item,
    required this.api,
    required this.catalog,
    this.line,
    this.summary,
    this.onPlay,
    this.onMore,
  });

  final Item item;
  final AreytoApi api;
  final Catalog catalog;

  /// What to say over the title: why it is here.
  final String? line;
  final String? summary;
  final VoidCallback? onPlay;
  final VoidCallback? onMore;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final size = MediaQuery.sizeOf(context);
    final layout = LayoutClass.at(context);
    final role = item.artIn(ArtUse.backdrop);
    final tall = role == 'poster' || role == 'cover';
    final compact = layout == LayoutClass.compact;
    final kind = catalog.kindOf(item)?.title ?? item.itemKind;
    final progress = item.progress;
    final text = Column(
      crossAxisAlignment: compact ? CrossAxisAlignment.center : CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(
          (line ?? kind).toUpperCase(),
          style: theme.textTheme.labelMedium?.copyWith(color: scheme.primary, letterSpacing: 1.6),
        ),
        const SizedBox(height: 6),
        Text(
          item.title ?? strings.untitled,
          maxLines: 2,
          overflow: TextOverflow.ellipsis,
          textAlign: compact ? TextAlign.center : TextAlign.start,
          style: (compact ? theme.textTheme.headlineMedium : theme.textTheme.headlineLarge)?.copyWith(
            shadows: [Shadow(color: scheme.surface, blurRadius: 16)],
          ),
        ),
        if (summary != null && summary!.isNotEmpty && !compact) ...[
          const SizedBox(height: 8),
          ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 560),
            child: Text(
              summary!,
              maxLines: 3,
              overflow: TextOverflow.ellipsis,
              style: theme.textTheme.bodyMedium?.copyWith(color: scheme.onSurfaceVariant),
            ),
          ),
        ],
        const SizedBox(height: 16),
        Wrap(
          spacing: 12,
          runSpacing: 8,
          alignment: compact ? WrapAlignment.center : WrapAlignment.start,
          children: [
            FilledButton.icon(
              key: const ValueKey('hero-play'),
              onPressed: onPlay,
              icon: const Icon(Icons.play_arrow_rounded),
              label: Text(progress != null && item.inProgress ? strings.resume : strings.play),
            ),
            OutlinedButton.icon(
              key: const ValueKey('hero-more'),
              onPressed: onMore,
              icon: const Icon(Icons.info_outline),
              label: Text(strings.more),
            ),
          ],
        ),
      ],
    );
    return SizedBox(
      key: ValueKey('hero:${item.ref}'),
      height: heroHeight(size, layout),
      child: Stack(
        fit: StackFit.expand,
        children: [
          if (tall && !compact)
            ImageFiltered(
              imageFilter: ImageFilter.blur(sigmaX: 28, sigmaY: 28, tileMode: TileMode.decal),
              child: ItemArt(item: item, api: api, roles: ArtUse.backdrop),
            )
          else
            ItemArt(item: item, api: api, roles: ArtUse.backdrop, alignment: Alignment.topCenter, iconSize: 72),
          DecoratedBox(
            decoration: BoxDecoration(gradient: scrim(scheme, start: compact ? 0.4 : 0.5)),
          ),
          if (!compact)
            DecoratedBox(
              decoration: BoxDecoration(
                gradient: scrim(scheme, from: Alignment.centerRight, to: Alignment.centerLeft, start: 0.3),
              ),
            ),
          if (tall && !compact)
            Positioned(
              right: 48,
              top: 72,
              bottom: 48,
              child: AspectRatio(
                aspectRatio: 2 / 3,
                child: ClipRRect(
                  borderRadius: BorderRadius.circular(12),
                  child: ItemArt(item: item, api: api, roles: ArtUse.tall),
                ),
              ),
            ),
          Positioned(
            left: compact ? 20 : 40,
            right: compact ? 20 : null,
            bottom: compact ? 20 : 40,
            child: ConstrainedBox(
              constraints: BoxConstraints(maxWidth: compact ? size.width : 620),
              child: text,
            ),
          ),
        ],
      ),
    );
  }
}

/// The hero's place while the home loads.
class HeroSkeleton extends StatelessWidget {
  const HeroSkeleton({super.key});

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    return SizedBox(
      key: const ValueKey('hero-skeleton'),
      height: heroHeight(MediaQuery.sizeOf(context), LayoutClass.at(context)),
      child: DecoratedBox(
        decoration: BoxDecoration(
          gradient: LinearGradient(
            begin: Alignment.topCenter,
            end: Alignment.bottomCenter,
            colors: [scheme.surfaceContainer, scheme.surface],
          ),
        ),
      ),
    );
  }
}
