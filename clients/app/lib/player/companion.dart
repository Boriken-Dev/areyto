import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../layout_store.dart';
import 'control.dart';

/// A list a companion's button opens over the picture, by a name of its own among the player's lists.
typedef CompanionList = ({String id, WidgetBuilder builder});

/// What goes along with an item as it plays: a button of its own and the list it opens, what it draws over the
/// picture, and its keys. It notifies when its button, its list or its keys change, never for what it draws.
abstract class Companion extends ChangeNotifier {
  /// Its button for the bar, beside the full screen button; null while there is nothing to offer. [open] opens its
  /// [list].
  Widget? button(BuildContext context, VoidCallback open);

  /// What its button opens; null while there is nothing to pick from. [close] closes it.
  CompanionList? list(VoidCallback close);

  /// What it draws over the picture, in the space the picture is shown in. It takes no taps.
  Widget overlay(BuildContext context);

  /// The keys it answers while the player has the keyboard.
  Map<ShortcutActivator, VoidCallback> get keys;
}

/// Makes the [Companion] of one opening of [item], played by what drives [control]. [covered] is how far the player's
/// bars, or a list over the foot, reach into the picture's space from its top and its foot.
typedef CompanionMaker = Companion Function({
  required Item item,
  required AreytoApi api,
  required MediaControl control,
  required ValueListenable<EdgeInsets> covered,
  required LayoutStore layout,
});
