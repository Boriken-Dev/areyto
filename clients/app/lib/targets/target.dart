import 'package:flutter/widgets.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../player/progress.dart';

/// A play target the app hosts (mode `render`): what it draws, by its output, and whether it can draw an item.
abstract interface class RenderTarget {
  /// Its id.
  String get id;

  /// What it draws, one of the outputs a render target names: `image`, `pages`, `records`, `platform`.
  String get output;

  /// Whether it draws [item] here, and why not.
  Fit fit(Item item);

  /// What it draws for [item], reading the item's bytes from the node through [api]; a target that knows the
  /// person's place (a time, a unit) tells [progress] as it moves.
  Widget open(BuildContext context, Item item, AreytoApi api, {ProgressKeeper? progress});
}
