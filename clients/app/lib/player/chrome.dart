import 'package:material_ui/material_ui.dart';

import '../api/models.dart';
import 'transport.dart';

/// The chrome an item is played in, from its shape alone.
enum ChromeKind {
  /// A recorded stream: position on its clock, seek.
  transport,

  /// A live stream: no seek bar, a badge and a way back to now.
  live,

  /// A sequence: page or spread, direction.
  reader,

  /// A single still: fit, zoom, pan.
  still,

  /// A container: its parts, and play all.
  browser,
}

/// The chrome for [shape]: by its structure, live or recorded for a stream; an output of rows takes a live badge
/// when the item is live and nothing else, since the table follows the clock itself.
ChromeKind chromeFor(Shape shape) => switch (shape.structure) {
  'stream' => shape.live ? ChromeKind.live : ChromeKind.transport,
  'sequence' => ChromeKind.reader,
  'container' => ChromeKind.browser,
  _ => shape.live ? ChromeKind.live : ChromeKind.still,
};

/// Puts what a target draws inside the chrome its item's shape calls for. The reader, the still view and the parts
/// browser carry their own controls; a stream's bar is drawn under the output.
class PlayerChrome extends StatelessWidget {
  const PlayerChrome({super.key, required this.shape, required this.child, this.transport});

  final Shape shape;
  final Widget child;

  /// A recorded stream's transport, when the target reports its position.
  final TransportBar? transport;

  @override
  Widget build(BuildContext context) => switch (chromeFor(shape)) {
    ChromeKind.live => Column(
      children: [
        const LiveBar(),
        Expanded(child: child),
      ],
    ),
    ChromeKind.transport => Column(
      children: [
        Expanded(child: child),
        ?transport,
      ],
    ),
    _ => child,
  };
}
