import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../player/progress.dart';
import '../player/reader.dart';
import '../strings.dart';
import 'target.dart';

/// Finds what draws an item's pages, or `null` when nothing the app holds reads its format.
typedef PageSourceFactory = PageSource? Function(Item item);

/// A sequence read page by page (output `pages`), in the direction and spreads of the item's shape.
class PagesTarget implements RenderTarget {
  const PagesTarget(this.sources);

  /// What the app can read pages from: render providers the app hosts.
  final List<PageSourceFactory> sources;

  PageSource? _source(Item item) {
    for (final find in sources) {
      final s = find(item);
      if (s != null) return s;
    }
    return null;
  }

  @override
  String get id => 'pages';

  @override
  String get output => 'pages';

  @override
  Fit fit(Item item) =>
      item.shape.sequence != null && _source(item) != null ? const Fit(direct: true) : Fit(reason: strings.noTarget);

  @override
  Widget open(BuildContext context, Item item, AreytoApi api, {ProgressKeeper? progress}) {
    final source = _source(item);
    final shape = item.shape.sequence;
    if (source == null || shape == null) return Center(child: Text(strings.noTarget));
    return PageReader(shape: shape, pages: source, initial: item.state?.unit ?? shape.start, onTurn: progress?.unit);
  }
}
