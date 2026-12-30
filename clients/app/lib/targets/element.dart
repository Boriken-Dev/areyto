import 'package:caney/playback.dart';

import 'element_none.dart' if (dart.library.js_interop) 'element_web.dart' as here;

/// What is still asked of the browser's media element itself, for want of it in the shared player.
class PictureElement {
  const PictureElement();

  /// Keeps the browser from laying a cast button of its own over the picture, where the player's Back is.
  void noRemote(PictureHost host) => here.noRemote(host);

  /// Where it is at this instant, finer than the player tells; null before it has read its stream, and off the web.
  Duration? now(PictureHost host) => here.now(host);
}
