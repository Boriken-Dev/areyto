import '../api/models.dart';
import '../strings.dart';

/// What a size is called: as the node names it, else by its lines.
String sizeName(PlaySize size) => size.name ?? strings.lines(size.height);

/// The most a size takes to be begun with where nothing is known of the link, in kilobits a second.
const int _modestKbps = 3000;

/// How much of what a link carried last a size may take to be begun with: a link seldom carries as much all the time.
const double _share = 0.7;

/// The size to begin with of [sizes], the smallest first: the largest a link that carried [linkKbps] last carries, and
/// where nothing is known a modest one, never the largest.
PlaySize? startingSize(List<PlaySize> sizes, int? linkKbps) {
  if (sizes.isEmpty) return null;
  final most = linkKbps == null ? _modestKbps : linkKbps * _share;
  final from = linkKbps == null && sizes.length > 1 ? sizes.sublist(0, sizes.length - 1) : sizes;
  return from.where((size) => size.rateKbps <= most).lastOrNull ?? from.first;
}

/// The choices to try of those a player takes, in the node's order, but for one: the item as it is goes after a choice
/// of several sizes, unless the link carried what it takes with room to spare. A player cannot move from it to less.
List<PlaybackChoice> inOrder(List<PlaybackChoice> taken, int? linkKbps) {
  final sized = taken.where((c) => c.sizes.isNotEmpty).firstOrNull;
  final original = taken.firstOrNull;
  if (sized == null || original == null || !original.original) return taken;
  final rate = original.rateKbps;
  if (rate != null && linkKbps != null && rate <= linkKbps * _share) return taken;
  return [
    sized,
    for (final c in taken)
      if (c != sized) c,
  ];
}
