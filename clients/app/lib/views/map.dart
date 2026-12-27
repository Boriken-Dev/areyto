import 'dart:async';
import 'dart:math' as math;

import 'package:caney/window_files.dart' show openLink;
import 'package:material_ui/material_ui.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:latlong2/latlong.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../strings.dart';

/// Where the set's items are: the node's clusters for the box in view and its zoom, and the traffic between placed
/// hosts as lines weighted by bytes. Tiles come from the node's first tile set, dimmed to sit in the dark theme, its
/// credit always readable over them; with no set, or none of its tiles answering, a line says so over a plain
/// background.
class MapView extends StatefulWidget {
  const MapView({super.key, required this.api, required this.query, this.onCluster, this.tileProvider});

  final AreytoApi api;
  final String query;

  /// Called with a cluster tapped; the map zooms into it when unset.
  final ValueChanged<Cluster>? onCluster;

  /// Where tiles come from; the node's tile route when unset.
  @visibleForTesting
  final TileProvider? tileProvider;

  @override
  State<MapView> createState() => _MapViewState();
}

class _MapViewState extends State<MapView> {
  final MapController _controller = MapController();
  MapAnswer? _answer;
  TileSet? _tiles;
  Object? _error;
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
    _load(zoom: 2);
  }

  @override
  void didUpdateWidget(MapView old) {
    super.didUpdateWidget(old);
    if (old.query != widget.query) {
      _fitted = false;
      _load(zoom: _ready ? _controller.camera.zoom.round() : 2);
    }
  }

  @override
  void dispose() {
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

  Future<void> _load({required int zoom, String? box}) async {
    try {
      final answer = await widget.api.map(query: widget.query, zoom: zoom.clamp(0, 22), box: box);
      if (!mounted) return;
      setState(() => _answer = answer);
      _fit();
      if (_points.isEmpty) _place();
    } on ApiRefusal catch (e) {
      if (mounted) setState(() => _error = e);
    }
  }

  void _place() {
    if (_placed) return;
    _placed = true;
    _redraw();
  }

  List<LatLng> get _points => [
    for (final c in _answer?.clusters ?? const <Cluster>[]) LatLng(c.lat, c.lon),
    for (final l in _answer?.lines ?? const <MapLine>[]) ...[LatLng(l.fromLat, l.fromLon), LatLng(l.toLat, l.toLon)],
  ];

  /// Brings the first answer's places into view, once.
  void _fit() {
    final points = _points;
    if (!_ready || _fitted || points.isEmpty) return;
    _fitted = true;
    if (points.toSet().length == 1) {
      _controller.move(points.first, math.max(_controller.camera.zoom, 8));
    } else {
      _controller.fitCamera(CameraFit.coordinates(coordinates: points, padding: const EdgeInsets.all(48)));
    }
    _place();
  }

  void _moved(MapEvent event) {
    if (event is! MapEventMoveEnd && event is! MapEventFlingAnimationEnd && event is! MapEventDoubleTapZoomEnd) {
      return;
    }
    if (_failed > 0) {
      _failed = 0;
      _askAgain.add(null);
    }
    final b = event.camera.visibleBounds;
    _load(zoom: event.camera.zoom.round(), box: '${b.west},${b.south},${b.east},${b.north}');
  }

  void _tapCluster(Cluster c) {
    final open = widget.onCluster;
    if (open != null) {
      open(c);
      return;
    }
    _controller.move(LatLng(c.lat, c.lon), _controller.camera.zoom + 2);
    final b = _controller.camera.visibleBounds;
    _load(zoom: _controller.camera.zoom.round(), box: '${b.west},${b.south},${b.east},${b.north}');
  }

  @override
  Widget build(BuildContext context) {
    if (_error != null) return Center(child: Text('$_error'));
    final answer = _answer;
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
          if (_noTiles || (tiles != null && _failed > 0 && !_anyShown))
            Align(
              alignment: Alignment.topCenter,
              child: _Line(text: _noTiles ? strings.mapNoTiles : strings.mapTilesFailed),
            ),
          if (answer == null) Center(child: Text(strings.loading)),
        ],
      ),
    );
  }

  static double _badge(int count) => 28 + 6 * math.log(math.max(count, 1)) / math.ln10 * 2;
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
