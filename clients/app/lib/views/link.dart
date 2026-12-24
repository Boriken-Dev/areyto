import 'package:flutter/services.dart';
import 'package:flutter/widgets.dart';

import '../api/models.dart';

/// How the app opens an item's page in a new tab of the browser, for a card or a row: a middle click, or a click with
/// Ctrl (Cmd on a Mac) held. None off the web, where there is no tab to open.
class ApartLinks extends InheritedWidget {
  const ApartLinks({super.key, required this.open, required super.child});

  /// Opens [Item]'s page in a new tab.
  final void Function(BuildContext context, Item item) open;

  static ApartLinks? of(BuildContext context) => context.dependOnInheritedWidgetOfExactType<ApartLinks>();

  /// Whether the click under way asks for a new tab: Ctrl or Cmd is held.
  static bool asked() {
    final keys = HardwareKeyboard.instance;
    return keys.isControlPressed || keys.isMetaPressed;
  }

  @override
  bool updateShouldNotify(ApartLinks oldWidget) => oldWidget.open != open;
}

/// What a middle click on [item] does where [ApartLinks] is given; null where it is not.
GestureTapUpCallback? apartTap(BuildContext context, Item item) {
  final links = ApartLinks.of(context);
  return links == null ? null : (_) => links.open(context, item);
}
