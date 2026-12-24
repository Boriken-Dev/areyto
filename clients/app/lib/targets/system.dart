import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../player/control.dart';
import '../player/progress.dart';
import '../strings.dart';
import 'platform_viewers.dart';
import 'target.dart';

/// The platform's own player (output `platform`), over the node's ticketed stream.
class SystemTarget implements RenderTarget {
  SystemTarget({PlatformViewers? viewers}) : viewers = viewers ?? PlatformViewers.current;

  final PlatformViewers viewers;

  @override
  String get id => 'system';

  @override
  String get output => 'platform';

  @override
  Fit fit(Item item) => item.shape.structure == 'stream' && viewers.plays(item.format)
      ? const Fit(direct: true)
      : Fit(reason: item.format == null ? strings.noFormat : strings.noPlayer(item.format!));

  @override
  Widget open(BuildContext context, Item item, AreytoApi api, {ProgressKeeper? progress}) => FutureBuilder<Ticket>(
    future: api.ticket(item.ref),
    builder: (context, ticket) => switch (ticket) {
      AsyncSnapshot(hasData: true, :final data?) => viewers.player(
        data.url,
        format: item.format,
        start: switch (item.state?.positionMs) {
          final int ms => Duration(milliseconds: ms),
          null => null,
        },
        onPosition: progress == null
            ? null
            : (at, playing, [length]) => progress.position(at, playing: playing, length: length),
        control: MediaControlScope.maybeOf(context),
      ),
      AsyncSnapshot(hasError: true, :final error) => Center(child: Text('$error')),
      _ => Center(child: Text(strings.loading)),
    },
  );
}
