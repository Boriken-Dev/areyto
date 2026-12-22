import 'package:flutter/widgets.dart';

import '../player/control.dart';

import 'platform_viewers_none.dart' if (dart.library.js_interop) 'platform_viewers_web.dart' as here;

/// The platform's own players the app can host, by what they play: a browser's media element on the web. Media3's
/// view on Android and a desktop engine join this table as they are added.
abstract interface class PlatformViewers {
  /// The table for the platform the app runs on.
  static PlatformViewers get current => here.viewers;

  /// Whether this platform has a player for [format] (a MIME type; `null` when the item names none).
  bool plays(String? format);

  /// The platform's player over [url], a ticketed stream of the node's, starting at [start]; it tells [onPosition]
  /// where it is as it plays, and when it pauses or ends (`playing` false). Given [control], it shows no controls of
  /// its own and takes that control's commands.
  Widget player(String url, {String? format, Duration? start, PositionCallback? onPosition, MediaControl? control});
}

/// Where a player is on its item's clock, whether it is playing, and the item's length when the player knows it.
typedef PositionCallback = void Function(Duration position, bool playing, [Duration? length]);

/// No player of the platform's own.
class NoPlatformViewers implements PlatformViewers {
  const NoPlatformViewers();

  @override
  bool plays(String? format) => false;

  @override
  Widget player(String url, {String? format, Duration? start, PositionCallback? onPosition, MediaControl? control}) =>
      const SizedBox();
}
