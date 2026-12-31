import 'package:caney_player/caney_player.dart' show AppPlayer, PlayerWay;
import 'package:flutter/widgets.dart';

import '../api/models.dart';

/// The player of a page that is open, as playing elsewhere sees it.
abstract interface class PagePlayer {
  /// The ref of the item it plays.
  String get ref;

  AppPlayer get player;

  /// Asks the node for the choices and tries them in order, from [start] (null: the beginning); null where none opened.
  Future<PlayerWay?> open({Duration? start, required bool paused});

  /// Called before the player is closed for the item to go to a device: the place is written now, and nothing that
  /// closing says is.
  void leaving();

  /// The player is closed.
  void left();
}

/// The pages with a player, held by what plays on devices: it opens them, and moves from them and to them.
abstract interface class PlayerPages {
  void attach(PagePlayer page);

  void detach(PagePlayer page);

  /// Opens the item on [page]'s player, unless it plays on a device.
  void openHere(PagePlayer page, {Duration? start});

  /// What the node answered that [ref]'s targets are.
  void offered(String ref, List<Offer> offers);
}

/// Hands the [PlayerPages] to what plays under it.
class PlayerPagesScope extends InheritedWidget {
  const PlayerPagesScope({super.key, required this.pages, required super.child});

  final PlayerPages pages;

  static PlayerPages? maybeOf(BuildContext context) => context.getInheritedWidgetOfExactType<PlayerPagesScope>()?.pages;

  @override
  bool updateShouldNotify(PlayerPagesScope old) => old.pages != pages;
}
