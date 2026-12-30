import 'package:caney_player/caney_player.dart';

import '../api/models.dart';
import '../strings.dart';

/// What a size is called: as the node names it, else by its lines.
String sizeName(PlaySize size) => size.name ?? strings.lines(size.height);

/// How much of what a link carried last a choice may take and still have room to spare: a link seldom carries as much
/// all the time.
const double _share = 0.7;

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

/// Which of the player's sizes is [size]: of those nearest to its lines, the one nearest to its rate. The player orders
/// them its own way, and leaves out what the browser does not play.
PlayerSize? sizeAmong(PlaySize size, List<PlayerSize> among) {
  (int, int) off(PlayerSize other) =>
      (((other.height ?? 0) - size.height).abs(), ((other.bitsPerSecond ?? 0) - size.rateKbps * 1000).abs());
  PlayerSize? best;
  for (final other in among) {
    if (best == null) {
      best = other;
      continue;
    }
    final (lines, rate) = off(other);
    final (leastLines, leastRate) = off(best);
    if (lines < leastLines || (lines == leastLines && rate < leastRate)) best = other;
  }
  return best;
}

/// The one of [sizes] that plays, of a player that moves between several.
PlaySize? playingSize(List<PlaySize> sizes, PlayerState state) => state.sizes.length < 2 || state.size == null
    ? null
    : sizes.where((size) => sizeAmong(size, state.sizes) == state.size).firstOrNull;
