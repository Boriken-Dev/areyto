import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../player/progress.dart';
import '../player/still.dart';
import '../strings.dart';
import 'target.dart';

/// A still picture (output `image`), decoded by the platform from the node's ticketed stream.
class PictureTarget implements RenderTarget {
  const PictureTarget();

  @override
  String get id => 'picture';

  @override
  String get output => 'image';

  @override
  Fit fit(Item item) => item.shape.structure == 'single' && (item.format ?? '').toLowerCase().startsWith('image/')
      ? const Fit(direct: true)
      : Fit(reason: strings.noTarget);

  @override
  Widget open(BuildContext context, Item item, AreytoApi api, {ProgressKeeper? progress}) => FutureBuilder<Ticket>(
    future: api.ticket(item.ref),
    builder: (context, ticket) => switch (ticket) {
      AsyncSnapshot(hasData: true, :final data?) => StillView(
        child: Image.network(data.url, fit: BoxFit.contain, errorBuilder: (_, e, _) => Text('$e')),
      ),
      AsyncSnapshot(hasError: true, :final error) => Center(child: Text('$error')),
      _ => Center(child: Text(strings.loading)),
    },
  );
}
