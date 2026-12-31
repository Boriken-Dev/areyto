import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../elsewhere/here.dart';
import '../player/browser.dart';
import '../player/chrome.dart';
import '../player/progress.dart';
import '../strings.dart';
import '../views/failed.dart';
import 'pages.dart';
import 'picture.dart';
import 'records.dart';
import 'session.dart';
import 'system.dart';
import 'target.dart';

export 'pages.dart' show PageSourceFactory;
export 'records.dart' show RowSourceFactory;
export 'target.dart';

/// The render targets the app hosts, in the order they are preferred.
class TargetRegistry {
  const TargetRegistry(this.targets);

  /// The targets every platform has: the platform's player, pictures, pages and rows. Pages and rows are drawn by
  /// what [pageSources] and [rowSources] find for an item.
  factory TargetRegistry.standard({
    List<PageSourceFactory> pageSources = const [],
    List<RowSourceFactory> rowSources = const [],
  }) => TargetRegistry([SystemTarget(), const PictureTarget(), PagesTarget(pageSources), RecordsTarget(rowSources)]);

  final List<RenderTarget> targets;

  /// The targets that draw [item] here.
  List<RenderTarget> fitting(Item item) => [
    for (final t in targets)
      if (t.fit(item).plays) t,
  ];

  /// Why nothing here draws [item]: the reason of the target its shape calls for, else the first given.
  String whyNot(Item item) {
    final wanted = switch (item.shape.structure) {
      'stream' => 'platform',
      'sequence' => 'pages',
      'single' => 'image',
      _ => null,
    };
    final reasons = [
      for (final t in targets)
        if (t.output == wanted) t.fit(item).reason,
      for (final t in targets) t.fit(item).reason,
    ];
    return reasons.whereType<String>().where((r) => r.isNotEmpty).firstOrNull ?? strings.noTarget;
  }
}

/// Plays an item: in the first render target here that fits it, inside the chrome its shape calls for, with the
/// node's own targets that fit it offered beside; a container shows its parts. With none of these it says so.
class ItemPlayer extends StatefulWidget {
  const ItemPlayer({super.key, required this.item, required this.registry, required this.api, this.onOpen});

  final Item item;
  final TargetRegistry registry;
  final AreytoApi api;

  /// Opens another item (a container's part).
  final ValueChanged<Item>? onOpen;

  @override
  State<ItemPlayer> createState() => _ItemPlayerState();
}

class _ItemPlayerState extends State<ItemPlayer> {
  List<Offer>? _offers;
  RenderTarget? _chosen;
  String? _started;

  /// The person's place in the item, written to the node as the target moves it, when the page is hidden and when the
  /// player closes.
  late final ProgressKeeper _progress = ProgressKeeper(api: widget.api, item: widget.item);
  late final AppLifecycleListener _lifecycle;

  @override
  void dispose() {
    _lifecycle.dispose();
    _progress.close();
    super.dispose();
  }

  @override
  void initState() {
    super.initState();
    _lifecycle = AppLifecycleListener(onHide: _progress.pause);
    widget.api
        .targets(widget.item.ref)
        .then(
          (offers) {
            if (!mounted) return;
            // A device is listed by the page's button, one that cannot take the item too.
            PlayerPagesScope.maybeOf(context)?.offered(widget.item.ref, offers);
            setState(() => _offers = offers.where((o) => o.fit.plays && o.mode != 'cast').toList());
          },
          onError: (Object _) {
            if (mounted) setState(() => _offers = const []);
          },
        );
  }

  Future<void> _start(Offer offer) async {
    try {
      final session = await widget.api.play(widget.item.ref, target: offer.target, destination: offer.destination.id);
      if (mounted) setState(() => _started = session);
    } on ApiRefusal catch (e) {
      if (mounted) ScaffoldMessenger.maybeOf(context)?.showSnackBar(SnackBar(content: Text(failureWords(e))));
    }
  }

  @override
  Widget build(BuildContext context) {
    final item = widget.item;
    final all = _offers;
    if (all == null) return Center(child: Text(strings.loading));
    // The node's render targets draw here, from a session; its other targets are offered beside.
    final sessions = <RenderTarget>[];
    final offers = <Offer>[];
    for (final o in all) {
      final output = sessionOutput(o, item);
      output == null ? offers.add(o) : sessions.add(SessionTarget(o, output));
    }
    final here = [...widget.registry.fitting(item), ...sessions];
    final container = item.shape.structure == 'container';
    if (here.isEmpty && offers.isEmpty && !container) return Center(child: Text(strings.noTarget));
    final chosen = _chosen != null && here.contains(_chosen) ? _chosen! : (here.isEmpty ? null : here.first);
    final Widget body = switch (chosen) {
      final RenderTarget t => PlayerChrome(
        shape: item.shape,
        child: t.open(context, item, widget.api, progress: _progress),
      ),
      null when container => PartsBrowser(item: item, api: widget.api, onOpen: widget.onOpen),
      null => Center(child: Text(_started == null ? '' : strings.play)),
    };
    return Column(
      children: [
        if (here.length > 1 || offers.isNotEmpty)
          Padding(
            padding: const EdgeInsets.all(8),
            child: Wrap(
              spacing: 8,
              runSpacing: 4,
              children: [
                if (here.length > 1)
                  for (final t in here)
                    ChoiceChip(
                      label: Text(t.output),
                      selected: t == chosen,
                      onSelected: (_) => setState(() => _chosen = t),
                    ),
                for (final o in offers)
                  Tooltip(
                    message: [if (o.needs.isNotEmpty) strings.needs(o.needs), ?o.notice].join('\n'),
                    child: ActionChip(
                      avatar: const Icon(Icons.play_arrow, size: 18),
                      label: Text(o.destination.name.isEmpty ? o.title : '${o.title}: ${o.destination.name}'),
                      onPressed: () => _start(o),
                    ),
                  ),
              ],
            ),
          ),
        Expanded(child: body),
      ],
    );
  }
}
