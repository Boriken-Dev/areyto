import 'package:material_ui/material_ui.dart';

import '../player/list_row.dart';
import 'subtitle_words.dart';

/// Off and each subtitle track, the one showing marked. [onPick] is told the track's place in [names], or null for Off.
class SubtitleList extends StatelessWidget {
  const SubtitleList({super.key, required this.names, this.showing, this.unreadable = false, required this.onPick});

  final List<String> names;

  /// The place in [names] of the one showing; null when none is.
  final int? showing;

  /// Whether the one showing cannot be read.
  final bool unreadable;
  final ValueChanged<int?> onPick;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    Widget row(String key, String title, bool selected, int? pick) {
      final tile = ListTile(
        key: ValueKey(key),
        minTileHeight: 56,
        selected: selected,
        autofocus: selected,
        title: Text(title),
        trailing: selected ? const Icon(Icons.check) : null,
        onTap: () => onPick(pick),
      );
      return selected ? InSight(child: tile) : tile;
    }

    return Column(
      mainAxisSize: MainAxisSize.min,
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(16, 8, 16, 8),
          child: Text(subtitleWords.title, style: theme.textTheme.titleMedium),
        ),
        if (unreadable)
          Padding(
            padding: const EdgeInsets.fromLTRB(16, 0, 16, 8),
            child: Text(
              subtitleWords.unreadable,
              key: const ValueKey('subtitles-unreadable'),
              style: theme.textTheme.bodyMedium?.copyWith(color: theme.colorScheme.error),
            ),
          ),
        row('subtitles-off', subtitleWords.off, showing == null, null),
        for (final (i, name) in names.indexed) row('subtitles-track:$i', name, showing == i, i),
      ],
    );
  }
}
