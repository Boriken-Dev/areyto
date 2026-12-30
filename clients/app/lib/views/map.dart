import 'dart:async';
import 'dart:math' as math;

import 'package:caney/window_files.dart' show openLink;
import 'package:material_ui/material_ui.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:latlong2/latlong.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../shell/scaffold_shell.dart';
import '../strings.dart';
import 'card.dart';
import 'failed.dart';

/// Where the set's items are: the node's clusters for the box in view and its zoom, and the traffic between placed
/// hosts as lines weighted by bytes. Tiles come from the node's first tile set, dimmed to sit in the dark theme, its
/// credit always readable over them; with no set, or none of its tiles answering, a line says so over a plain
/// background.
///
/// A place holding one item opens it; one holding more shows them in a panel, beside a wide map and under a narrow one,
/// while the map stays where it is. An answer that does not come leaves what is drawn, says so and is asked for again.
class MapView extends StatefulWidget {
  const MapView({
    super.key,
    required this.api,
    required this.query,
    this.catalog = const Catalog([]),
    this.onOpen,
    this.onMenu,
    this.tileProvider,
  });

  final AreytoApi api;
  final String query;

  /// The kinds the items' cards take their shapes from.
  final Catalog catalog;

  /// Opens an item among those of its place.
  final void Function(Item item, List<Item> among)? onOpen;

  /// Opens an item's menu.
  final ItemMenuAt? onMenu;

  /// Where tiles come from; the node's tile route when unset.
  @visibleForTesting
  final TileProvider? tileProvider;

  @override
  State<MapView> createState() => _MapViewState();
}

/// The deepest zoom the node groups places at.
const int _deepest = 20;

/// The zoom the whole set is asked at first, to learn where it is: one of its cells fits in a view at that zoom, so a
/// set in one cell is in view wherever in it the items are.
const int _whole = 8;

/// The term for the items inside [c], a cell of the node's grid at [zoom]: the globe is `2^zoom` cells a side, counted
/// from the antimeridian eastwards and from the south pole northwards.
@visibleForTesting
String placeTerm(Cluster c, int zoom) {
  final side = 1 << zoom;
  final (width, height) = (360 / side, 180 / side);
  final (west, south) = (c.x * width - 180, c.y * height - 90);
  return 'place:within:$west,$south,${west + width},${south + height}';
}

class _MapViewState extends State<MapView> {
  final MapController _controller = MapController();
  MapAnswer? _answer;
  TileSet? _tiles;
  ApiRefusal? _error;

  /// Counts what was asked: an answer to an earlier question than the last is dropped.
  int _asked = 0;

  /// Counts the places tapped, a change of the query among them: what one of them holds is opened only while it is
  /// the last.
  int _tapped = 0;

  /// Asks again for what did not come, a little later each time.
  Timer? _again;
  int _tries = 0;

  /// The query of the place whose items the panel shows.
  String? _place;

  /// Whether the place tapped last could not be read.
  bool _placeFailed = false;

  bool _ready = false;
  bool _fitted = false;

  /// Whether the first view is where it will be shown: tiles are asked for from then on, none for the view before.
  bool _placed = false;

  /// Whether the node was asked for its tile sets and answered with none, or could not answer.
  bool _noTiles = false;

  /// Tiles that failed since the last move: asked again on the next one.
  int _failed = 0;

  /// Whether any tile has been drawn; while none has and some failed, the map says the tiles do not answer.
  bool _anyShown = false;

  /// Tells the tile layer to drop its tiles and ask for those in view again.
  final StreamController<void> _askAgain = StreamController.broadcast();

  @override
  void initState() {
    super.initState();
    _loadTiles();
    _load(zoom: _whole);
  }

  @override
  void didUpdateWidget(MapView old) {
    super.didUpdateWidget(old);
    if (old.query != widget.query) {
      _fitted = false;
      _place = null;
      _placeFailed = false;
      _tapped++;
      _load(zoom: _whole);
    }
  }

  @override
  void dispose() {
    _again?.cancel();
    _controller.dispose();
    unawaited(_askAgain.close());
    super.dispose();
  }

  Future<void> _loadTiles() async {
    try {
      final sets = await widget.api.tileSets();
      if (!mounted) return;
      setState(() {
        _tiles = sets.isEmpty ? null : sets.first;
        _noTiles = sets.isEmpty;
      });
    } on ApiRefusal {
      // The clusters and lines are drawn on the plain background, and a line says why.
      if (mounted) setState(() => _noTiles = true);
    }
  }

  void _tileFailed(TileImage tile, Object error, StackTrace? stack) {
    _failed++;
    if (!_anyShown && _failed == 1) _redraw();
  }

  /// Draws again once what runs now is done: the tile layer reports while it builds.
  void _redraw() => scheduleMicrotask(() {
    if (mounted) setState(() {});
  });

  void _tileShown() {
    if (_anyShown) return;
    _anyShown = true;
    if (_failed > 0) _redraw();
  }

  /// A tile drawn: dimmed, so the light map sits in the dark theme; the clusters and lines over it keep their colours.
  Widget _tile(BuildContext context, Widget tile, TileImage image) {
    final dimmed = ColorFiltered(colorFilter: _dimmed, child: tile);
    return _anyShown ? dimmed : _Watched(image: image, onShown: _tileShown, child: dimmed);
  }

  /// Three quarters of the light, a fifth of the colour taken out.
  static const ColorFilter _dimmed = ColorFilter.matrix(<double>[
    0.62, 0.10, 0.03, 0, 0, //
    0.05, 0.67, 0.03, 0, 0, //
    0.05, 0.10, 0.60, 0, 0, //
    0, 0, 0, 1, 0, //
  ]);

  static const List<Duration> _waits = [Duration(seconds: 1), Duration(seconds: 3), Duration(seconds: 8)];

  Future<void> _load({required int zoom, String? box, bool again = false}) async {
    _again?.cancel();
    if (!again) _tries = 0;
    final asked = ++_asked;
    try {
      final answer = await widget.api.map(query: widget.query, zoom: zoom.clamp(0, _deepest), box: box);
      if (!mounted || asked != _asked) return;
      setState(() {
        _answer = answer;
        _error = null;
      });
      _fit();
      if (_points.isEmpty) _show();
    } on ApiRefusal catch (e) {
      if (!mounted || asked != _asked) return;
      setState(() => _error = e);
      // Asked again only when no answer came or the node failed: what it refused it refuses again.
      if ((e.status == 0 || e.status >= 500) && _tries < _waits.length) {
        _again = Timer(_waits[_tries++], () => _load(zoom: zoom, box: box, again: true));
      }
    }
  }

  void _show() {
    if (_placed) return;
    _placed = true;
    _redraw();
  }

  List<LatLng> get _points => [
    for (final c in _answer?.clusters ?? const <Cluster>[]) LatLng(c.lat, c.lon),
    for (final l in _answer?.lines ?? const <MapLine>[]) ...[LatLng(l.fromLat, l.fromLon), LatLng(l.toLat, l.toLon)],
  ];

  /// Brings the first answer's places into view, once, and asks for them as that view groups them.
  void _fit() {
    final points = _points;
    if (!_ready || _fitted || points.isEmpty) return;
    _fitted = true;
    if (points.toSet().length == 1) {
      _controller.move(points.first, math.max(_controller.camera.zoom, _whole.toDouble()));
    } else {
      _controller.fitCamera(CameraFit.coordinates(coordinates: points, padding: const EdgeInsets.all(48)));
    }
    _show();
    _loadView();
  }

  void _moved(MapEvent event) {
    if (event is! MapEventMoveEnd && event is! MapEventFlingAnimationEnd && event is! MapEventDoubleTapZoomEnd) {
      return;
    }
    if (_failed > 0) {
      _failed = 0;
      _askAgain.add(null);
    }
    _loadView();
  }

  /// Asks for what is in view now.
  void _loadView() {
    final camera = _controller.camera;
    final b = camera.visibleBounds;
    _load(zoom: camera.zoom.round(), box: '${b.west},${b.south},${b.east},${b.north}');
  }

  /// Opens the one item of a place, or shows the items of a place with more.
  Future<void> _tapCluster(Cluster c) async {
    final tapped = ++_tapped;
    final place = [widget.query, placeTerm(c, _answer!.zoom)].where((t) => t.trim().isNotEmpty).join(' ');
    if (c.count > 1) {
      setState(() {
        _placeFailed = false;
        _place = place;
      });
      return;
    }
    try {
      final page = await widget.api.items(query: place, limit: 2);
      if (!mounted || tapped != _tapped) return;
      setState(() {
        _placeFailed = false;
        if (page.items.length != 1) _place = place;
      });
      if (page.items.length == 1) widget.onOpen?.call(page.items.single, page.items);
    } on ApiRefusal {
      if (mounted && tapped == _tapped) setState(() => _placeFailed = true);
    }
  }

  @override
  Widget build(BuildContext context) {
    final answer = _answer;
    if (_error != null && answer == null) {
      return Center(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Text(failureWords(_error!), textAlign: TextAlign.center),
            const SizedBox(height: 12),
            OutlinedButton(
              key: const ValueKey('map:retry'),
              onPressed: () => _load(zoom: _whole),
              child: Text(strings.retry),
            ),
          ],
        ),
      );
    }
    final place = _place;
    return LayoutBuilder(
      builder: (context, box) {
        final beside = LayoutClass.of(box.maxWidth) != LayoutClass.compact;
        return Flex(
          direction: beside ? Axis.horizontal : Axis.vertical,
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            Expanded(child: _map(context, answer)),
            if (place != null)
              SizedBox(
                width: beside ? math.min(360, box.maxWidth / 2) : null,
                height: beside ? null : box.maxHeight / 2,
                child: _PlaceItems(
                  key: ValueKey('place:$place'),
                  api: widget.api,
                  query: place,
                  catalog: widget.catalog,
                  onOpen: widget.onOpen,
                  onMenu: widget.onMenu,
                  onClose: () => setState(() => _place = null),
                ),
              ),
          ],
        );
      },
    );
  }

  Widget _map(BuildContext context, MapAnswer? answer) {
    final theme = Theme.of(context);
    final most = (answer?.lines ?? const <MapLine>[]).fold<int>(1, (m, l) => math.max(m, l.bytes));
    final tiles = _tiles;
    // A drag moves the map, on words too.
    return SelectionContainer.disabled(
      child: FlutterMap(
        mapController: _controller,
        options: MapOptions(
          initialCenter: const LatLng(20, 0),
          initialZoom: 2,
          maxZoom: _deepest.toDouble(),
          backgroundColor: theme.colorScheme.surfaceContainerLow,
          onMapReady: () {
            _ready = true;
            _fit();
          },
          onMapEvent: _moved,
        ),
        children: [
          if (tiles != null && _placed)
            TileLayer(
              urlTemplate: widget.api.tileTemplate(tiles.set),
              minZoom: tiles.minZoom.toDouble(),
              maxNativeZoom: tiles.maxZoom,
              // The browser keeps the tiles as long as the node says; a failed one leaves its place empty.
              tileProvider:
                  widget.tileProvider ??
                  NetworkTileProvider(headers: widget.api.headers, cachingProvider: const DisabledMapCachingProvider()),
              tileBuilder: _tile,
              errorTileCallback: _tileFailed,
              evictErrorTileStrategy: EvictErrorTileStrategy.notVisibleRespectMargin,
              // Only the tiles in view: a tile service asks that nothing be fetched ahead.
              panBuffer: 0,
              reset: _askAgain.stream,
            ),
          if (answer != null && answer.lines.isNotEmpty)
            PolylineLayer(
              polylines: [
                for (final l in answer.lines)
                  Polyline(
                    points: [LatLng(l.fromLat, l.fromLon), LatLng(l.toLat, l.toLon)],
                    strokeWidth: 1.5 + 6 * l.bytes / most,
                    color: theme.colorScheme.tertiary.withValues(alpha: 0.8),
                  ),
              ],
            ),
          if (answer != null)
            MarkerLayer(
              markers: [
                for (final c in answer.clusters)
                  Marker(
                    point: LatLng(c.lat, c.lon),
                    width: _badge(c.count),
                    height: _badge(c.count),
                    child: GestureDetector(
                      key: ValueKey('cluster:${c.x}:${c.y}'),
                      onTap: () => _tapCluster(c),
                      child: DecoratedBox(
                        decoration: BoxDecoration(color: theme.colorScheme.primary, shape: BoxShape.circle),
                        child: Center(
                          child: Text('${c.count}', style: TextStyle(color: theme.colorScheme.onPrimary)),
                        ),
                      ),
                    ),
                  ),
              ],
            ),
          if (tiles?.attribution case final String credit when credit.isNotEmpty)
            Align(
              alignment: AlignmentDirectional.bottomEnd,
              child: _Credit(credit: credit, copyright: tiles?.copyright),
            ),
          if (_line case final String line)
            Align(
              alignment: Alignment.topCenter,
              child: _Line(text: line),
            ),
          if (answer == null) Center(child: Text(strings.loading)),
        ],
      ),
    );
  }

  /// What the line over the map says is missing, when something is.
  String? get _line {
    if (_error != null) return strings.mapPlacesFailed;
    if (_placeFailed) return strings.mapPlaceFailed;
    if (_noTiles) return strings.mapNoTiles;
    return _tiles != null && _failed > 0 && !_anyShown ? strings.mapTilesFailed : null;
  }

  static double _badge(int count) => 28 + 6 * math.log(math.max(count, 1)) / math.ln10 * 2;
}

/// The items of one place as cards, a page at a time.
class _PlaceItems extends StatefulWidget {
  const _PlaceItems({
    super.key,
    required this.api,
    required this.query,
    required this.catalog,
    required this.onClose,
    this.onOpen,
    this.onMenu,
  });

  final AreytoApi api;
  final String query;
  final Catalog catalog;
  final VoidCallback onClose;
  final void Function(Item item, List<Item> among)? onOpen;
  final ItemMenuAt? onMenu;

  @override
  State<_PlaceItems> createState() => _PlaceItemsState();
}

class _PlaceItemsState extends State<_PlaceItems> {
  final Completer<void> _gone = Completer();
  List<Item> _items = const [];
  int? _total;
  bool _loading = false;
  bool _failed = false;

  @override
  void initState() {
    super.initState();
    _more();
  }

  @override
  void dispose() {
    _gone.complete();
    super.dispose();
  }

  Future<void> _more() async {
    if (_loading) return;
    setState(() {
      _loading = true;
      _failed = false;
    });
    try {
      final page = await widget.api.items(query: widget.query, offset: _items.length, cancel: _gone.future);
      if (!mounted) return;
      setState(() {
        _items = [..._items, ...page.items];
        _total = page.items.isEmpty ? _items.length : page.total;
      });
    } on ApiRefusal {
      if (mounted) setState(() => _failed = true);
    } finally {
      if (mounted) setState(() => _loading = false);
    }
  }

  /// Asks for the next page near the end. What scrolls here is not the page's own list: nothing above hears of it.
  bool _scrolled(ScrollNotification n) {
    final total = _total;
    if (n.metrics.extentAfter < 800 && total != null && _items.length < total && !_failed) _more();
    return true;
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final total = _total;
    final Widget? after = _failed
        ? Padding(
            padding: const EdgeInsets.all(16),
            child: Center(
              child: OutlinedButton(key: const ValueKey('place-retry'), onPressed: _more, child: Text(strings.retry)),
            ),
          )
        : total == null || _items.length < total
        ? const Padding(
            padding: EdgeInsets.all(16),
            child: Center(child: SizedBox.square(dimension: 28, child: CircularProgressIndicator(strokeWidth: 3))),
          )
        : null;
    return Material(
      key: const ValueKey('place-items'),
      color: theme.colorScheme.surface,
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Padding(
            padding: const EdgeInsets.fromLTRB(16, 4, 4, 4),
            child: Row(
              children: [
                Expanded(
                  child: Text(
                    total == null ? strings.mapHere : strings.mapItemsHere(total),
                    style: theme.textTheme.titleMedium,
                    maxLines: 1,
                    overflow: TextOverflow.ellipsis,
                  ),
                ),
                IconButton(
                  key: const ValueKey('place-close'),
                  tooltip: strings.close,
                  icon: const Icon(Icons.close),
                  onPressed: widget.onClose,
                ),
              ],
            ),
          ),
          Expanded(
            child: _items.isEmpty && after != null
                ? Center(child: after)
                : NotificationListener<ScrollNotification>(
                    onNotification: _scrolled,
                    child: CardView(
                      items: _items,
                      catalog: widget.catalog,
                      api: widget.api,
                      onOpen: widget.onOpen == null ? null : (item) => widget.onOpen!(item, _items),
                      onMenu: widget.onMenu,
                      footer: after,
                    ),
                  ),
          ),
        ],
      ),
    );
  }
}

/// The tile set's credit, on a plate of its own so it reads over any tile; a link to its copyright page when the set
/// names one.
class _Credit extends StatelessWidget {
  const _Credit({required this.credit, this.copyright});

  final String credit;
  final String? copyright;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final page = switch (copyright) {
      final String address when address.isNotEmpty => Uri.tryParse(address),
      _ => null,
    };
    final style = theme.textTheme.bodySmall?.copyWith(
      color: scheme.onSurface,
      decoration: page == null ? null : TextDecoration.underline,
      decorationColor: scheme.onSurface,
    );
    final text = Padding(
      padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 4),
      child: Text(credit, style: style),
    );
    return Padding(
      padding: const EdgeInsets.all(6),
      child: Material(
        key: const ValueKey('map:credit'),
        color: scheme.surface.withValues(alpha: 0.88),
        borderRadius: BorderRadius.circular(6),
        clipBehavior: Clip.antiAlias,
        child: page == null
            ? text
            : Semantics(
                link: true,
                label: strings.mapCredit(credit),
                excludeSemantics: true,
                child: InkWell(onTap: () => unawaited(openLink(context, page)), child: text),
              ),
      ),
    );
  }
}

/// One line over the map, saying what is missing from it.
class _Line extends StatelessWidget {
  const _Line({required this.text});

  final String text;

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    return Padding(
      padding: const EdgeInsets.all(8),
      child: Material(
        key: const ValueKey('map:line'),
        color: scheme.surfaceContainerHigh.withValues(alpha: 0.94),
        borderRadius: BorderRadius.circular(8),
        child: Padding(
          padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 8),
          child: Text(text, style: TextStyle(color: scheme.onSurface)),
        ),
      ),
    );
  }
}

/// A tile, telling [onShown] once its picture is loaded: the layer does not build again when one tile finishes.
class _Watched extends StatefulWidget {
  const _Watched({required this.image, required this.onShown, required this.child});

  final TileImage image;
  final VoidCallback onShown;
  final Widget child;

  @override
  State<_Watched> createState() => _WatchedState();
}

class _WatchedState extends State<_Watched> {
  @override
  void initState() {
    super.initState();
    widget.image.addListener(_changed);
    _changed();
  }

  @override
  void didUpdateWidget(_Watched old) {
    super.didUpdateWidget(old);
    if (old.image != widget.image) {
      old.image.removeListener(_changed);
      widget.image.addListener(_changed);
      _changed();
    }
  }

  @override
  void dispose() {
    widget.image.removeListener(_changed);
    super.dispose();
  }

  void _changed() {
    if (widget.image.imageInfo != null && !widget.image.loadError) widget.onShown();
  }

  @override
  Widget build(BuildContext context) => widget.child;
}
