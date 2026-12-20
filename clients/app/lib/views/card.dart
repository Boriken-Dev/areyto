import 'package:material_ui/material_ui.dart';

import '../api/models.dart';
import '../strings.dart';
import 'icon.dart';

/// Width over height of a card's picture, by the card shape an item kind names; square when it names none.
double cardAspect(String? card) => switch (card) {
  'poster' => 2 / 3,
  'wide' => 16 / 9,
  'portrait' => 3 / 4,
  _ => 1.0,
};

/// The items as cards: each in its kind's shape, its icon or picture, its title and one line under it.
class CardView extends StatelessWidget {
  const CardView({super.key, required this.items, required this.catalog, this.onOpen, this.headers = const {}});

  final List<Item> items;
  final Catalog catalog;
  final ValueChanged<Item>? onOpen;
  final Map<String, String> headers;

  /// The height every card's picture is drawn at; its width follows its shape.
  static const double pictureHeight = 180;

  @override
  Widget build(BuildContext context) {
    if (items.isEmpty) return Center(child: Text(strings.empty));
    return SingleChildScrollView(
      padding: const EdgeInsets.all(12),
      child: Wrap(spacing: 12, runSpacing: 12, children: [for (final item in items) _card(context, item)]),
    );
  }

  Widget _card(BuildContext context, Item item) {
    final kind = catalog.kindOf(item);
    final aspect = cardAspect(kind?.card);
    final theme = Theme.of(context);
    final progress = item.progress;
    return SizedBox(
      key: ValueKey('card:${item.ref}'),
      width: pictureHeight * aspect,
      child: InkWell(
        onTap: onOpen == null ? null : () => onOpen!(item),
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            AspectRatio(
              key: ValueKey('card-picture:${item.ref}'),
              aspectRatio: aspect,
              child: ClipRRect(
                borderRadius: BorderRadius.circular(8),
                child: ColoredBox(
                  color: theme.colorScheme.surfaceContainerHighest,
                  child: Stack(
                    children: [
                      Center(
                        child: ItemIcon(icon: item.icon, size: 40, headers: headers),
                      ),
                      if (progress != null)
                        Positioned(
                          left: 0,
                          right: 0,
                          bottom: 0,
                          child: LinearProgressIndicator(key: ValueKey('card-progress:${item.ref}'), value: progress),
                        ),
                    ],
                  ),
                ),
              ),
            ),
            const SizedBox(height: 4),
            Text(
              item.title ?? strings.untitled,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: theme.textTheme.titleSmall,
            ),
            Text(
              kind?.title ?? item.itemKind,
              maxLines: 1,
              overflow: TextOverflow.ellipsis,
              style: theme.textTheme.bodySmall,
            ),
          ],
        ),
      ),
    );
  }
}
