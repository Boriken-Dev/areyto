import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import 'node_address.dart';
import 'strings.dart';

/// Loads a deferred library: the `loadLibrary` of a `deferred as` import.
typedef LoadPart = Future<void> Function();

/// Shows what a deferred library draws: a quiet placeholder while it loads, then [builder]. A failed load says so with
/// a way to try again, and on the web one to reload the page (a node updated under an open page serves other parts).
/// Each part is fetched once, however many views ask for it; a failure is not kept.
class DeferredView extends StatefulWidget {
  const DeferredView({super.key, required this.name, required this.load, required this.builder, this.page = false});

  /// What the part is called, so that every view of it shares one load.
  final String name;
  final LoadPart load;
  final WidgetBuilder builder;

  /// Whether this fills a route: while it loads or after it fails, a bar with a way back is drawn over it.
  final bool page;

  static final Map<String, Future<void>> _loads = {};

  /// The load of part [name], started if it was not; one that failed is started again.
  static Future<void> loading(String name, LoadPart load) => _loads[name] ??= load().then(
    (_) {},
    onError: (Object e, StackTrace s) {
      _loads.remove(name);
      Error.throwWithStackTrace(e, s);
    },
  );

  /// Forgets the parts loaded: a test's future never completes in the next test, whose clock is another.
  @visibleForTesting
  static void forgetLoads() => _loads.clear();

  @override
  State<DeferredView> createState() => _DeferredViewState();
}

class _DeferredViewState extends State<DeferredView> {
  late Future<void> _load = DeferredView.loading(widget.name, widget.load);

  void _retry() {
    final again = DeferredView.loading(widget.name, widget.load);
    setState(() {
      _load = again;
    });
  }

  @override
  Widget build(BuildContext context) => FutureBuilder<void>(
    future: _load,
    builder: (context, snapshot) {
      if (snapshot.connectionState == ConnectionState.done && !snapshot.hasError) return widget.builder(context);
      final Widget waiting;
      if (snapshot.hasError) {
        waiting = Center(
          child: Padding(
            padding: const EdgeInsets.all(16),
            child: Column(
              mainAxisSize: MainAxisSize.min,
              children: [
                Text(strings.partFailed, textAlign: TextAlign.center),
                const SizedBox(height: 8),
                Wrap(
                  spacing: 8,
                  children: [
                    TextButton(onPressed: _retry, child: Text(strings.retry)),
                    if (kIsWeb) TextButton(onPressed: reloadPage, child: Text(strings.reload)),
                  ],
                ),
              ],
            ),
          ),
        );
      } else {
        waiting = const Center(child: SizedBox.square(dimension: 24, child: CircularProgressIndicator(strokeWidth: 2)));
      }
      return widget.page ? Scaffold(appBar: AppBar(), body: waiting) : waiting;
    },
  );
}
