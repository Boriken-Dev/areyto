import 'package:caney/shell.dart' show DeferredPart, DeferredView;
import 'package:material_ui/material_ui.dart';

/// A part that fills a route: until it is here, a bar with a way back stands over caney's [DeferredView].
class DeferredPage extends StatelessWidget {
  const DeferredPage({super.key, required this.part, required this.builder});

  final DeferredPart part;
  final WidgetBuilder builder;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: part,
    builder: (context, _) => part.isReady
        ? builder(context)
        : Scaffold(
            appBar: AppBar(),
            body: DeferredView(part: part, builder: builder),
          ),
  );
}
