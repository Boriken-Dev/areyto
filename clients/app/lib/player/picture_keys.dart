import 'package:flutter/widgets.dart';

/// The keys a picture has a use for, where what holds it keeps the keyboard: a reader's arrows turn its pages.
class PictureKeys {
  /// Asked while the keyboard is on the picture as a whole; `ignored` leaves a key to what holds it.
  FocusOnKeyEventCallback? use;
}

/// Hands [PictureKeys] to the picture drawn under it, which names its keys there for as long as it is drawn.
class PictureKeysScope extends InheritedWidget {
  const PictureKeysScope({super.key, required this.keys, required super.child});

  final PictureKeys keys;

  static PictureKeys? maybeOf(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<PictureKeysScope>()?.keys;

  @override
  bool updateShouldNotify(PictureKeysScope old) => old.keys != keys;
}
