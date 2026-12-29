import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../layout_store.dart';
import 'control.dart';

/// What goes along with an item as it plays: a button of its own, what it draws over the picture, and its keys. It
/// notifies when its button or its keys change, never for what it draws.
abstract class Companion extends ChangeNotifier {
  /// Its button for the bar, beside the full screen button; null while there is nothing to offer. [used] is called
  /// when the person has used it.
  Widget? button(BuildContext context, VoidCallback used);

  /// What it draws over the picture, in the space the picture is shown in. It takes no taps.
  Widget overlay(BuildContext context);

  /// The keys it answers while the player has the keyboard.
  Map<ShortcutActivator, VoidCallback> get keys;
}

/// Makes the [Companion] of one opening of [item], played by what drives [control]. [covered] is how much of the foot
/// of the picture's space the player's bars lie over.
typedef CompanionMaker = Companion Function({
  required Item item,
  required AreytoApi api,
  required MediaControl control,
  required ValueListenable<double> covered,
  required LayoutStore layout,
});
