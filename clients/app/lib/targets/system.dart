import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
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
      : Fit(reason: strings.noTarget);

  @override
  Widget open(BuildContext context, Item item, AreytoApi api) => FutureBuilder<Ticket>(
    future: api.ticket(item.ref),
    builder: (context, ticket) => switch (ticket) {
      AsyncSnapshot(hasData: true, :final data?) => viewers.player(data.url, format: item.format),
      AsyncSnapshot(hasError: true, :final error) => Center(child: Text('$error')),
      _ => Center(child: Text(strings.loading)),
    },
  );
}
