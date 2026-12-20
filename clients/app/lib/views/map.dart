import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:latlong2/latlong.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../strings.dart';

/// Where the set's items are: the node's clusters for the box in view and its zoom, and the traffic between placed
/// hosts as lines weighted by bytes. Tiles come from the node's first tile set; the map draws none when it has none.
class MapView extends StatefulWidget {
  const MapView({super.key, required this.api, required this.query, this.onCluster});

  final AreytoApi api;
  final String query;

  /// Called with a cluster tapped; the map zooms into it when unset.
  final ValueChanged<Cluster>? onCluster;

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
    super.dispose();
  }

  Future<void> _loadTiles() async {
    try {
      final sets = await widget.api.tileSets();
      if (mounted && sets.isNotEmpty) setState(() => _tiles = sets.first);
    } on ApiRefusal {
      // No tiles: the clusters and lines are drawn on the bare background.
    }
  }

  Future<void> _load({required int zoom, String? box}) async {
    try {
      final answer = await widget.api.map(query: widget.query, zoom: zoom.clamp(0, 22), box: box);
      if (!mounted) return;
      setState(() => _answer = answer);
      _fit();
    } on ApiRefusal catch (e) {
      if (mounted) setState(() => _error = e);
    }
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
  }

  void _moved(MapEvent event) {
    if (event is! MapEventMoveEnd && event is! MapEventFlingAnimationEnd && event is! MapEventDoubleTapZoomEnd) {
      return;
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
    return FlutterMap(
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
        if (tiles != null)
          TileLayer(
            urlTemplate: widget.api.tileTemplate(tiles.set),
            minZoom: tiles.minZoom.toDouble(),
            maxNativeZoom: tiles.maxZoom,
            tileProvider: NetworkTileProvider(
              headers: widget.api.headers,
              cachingProvider: const DisabledMapCachingProvider(),
            ),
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
            child: Padding(
              padding: const EdgeInsets.all(4),
              child: Text(credit, style: theme.textTheme.bodySmall),
            ),
          ),
        if (answer == null) Center(child: Text(strings.loading)),
      ],
    );
  }

  static double _badge(int count) => 28 + 6 * math.log(math.max(count, 1)) / math.ln10 * 2;
}
