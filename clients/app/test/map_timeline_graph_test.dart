import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/views/graph.dart';
import 'package:areyto_app/views/map.dart';
import 'package:areyto_app/views/timeline.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';

import 'support/fake_api.dart';

Widget host(Widget child) => MaterialApp(
  home: Scaffold(body: SizedBox(width: 800, height: 600, child: child)),
);

void main() {
  testWidgets('the map draws the clusters the node answers and one line per source and destination pair', (
    tester,
  ) async {
    final api = FakeApi(
      mapAnswer: const MapAnswer(
        zoom: 2,
        clusters: [
          Cluster(count: 12, lat: 18.4, lon: -66.1, x: 1, y: 2),
          Cluster(count: 3, lat: 40.7, lon: -74.0, x: 1, y: 3),
        ],
        lines: [MapLine(from: 'h1', to: 'h2', fromLat: 18.4, fromLon: -66.1, toLat: 40.7, toLon: -74.0, bytes: 4096)],
      ),
    );
    await tester.pumpWidget(host(MapView(api: api, query: '')));
    await tester.pumpAndSettle();

    expect(find.byKey(const ValueKey('cluster:1:2')), findsOneWidget);
    expect(find.byKey(const ValueKey('cluster:1:3')), findsOneWidget);
    expect(find.text('12'), findsOneWidget);
    expect(find.text('3'), findsOneWidget);
    final layers = tester.widgetList<PolylineLayer>(find.byWidgetPredicate((w) => w is PolylineLayer)).toList();
    expect(layers, hasLength(1));
    expect(layers.single.polylines, hasLength(1));
    expect(layers.single.polylines.single.points, hasLength(2));
  });

  testWidgets('the timeline draws one bar per bucket of the histogram', (tester) async {
    final api = FakeApi(
      timelineAnswer: const Timeline(
        unit: 'year',
        buckets: [
          Bucket(label: '2024', count: 4),
          Bucket(label: '2025', count: 9),
          Bucket(label: '2026', count: 1),
        ],
      ),
    );
    await tester.pumpWidget(host(TimelineView(api: api, query: '')));
    await tester.pumpAndSettle();

    for (final label in ['2024', '2025', '2026']) {
      expect(find.byKey(ValueKey('bucket:$label')), findsOneWidget, reason: label);
    }
    final tall = tester.getSize(find.byKey(const ValueKey('bar:2025'))).height;
    final short = tester.getSize(find.byKey(const ValueKey('bar:2026'))).height;
    expect(tall, greaterThan(short));

    await tester.tap(find.byKey(const ValueKey('bucket:2025')));
    await tester.pumpAndSettle();
    expect(api.asked.last, 'timeline month time:during:2025');
  });

  testWidgets('the graph draws its nodes and edges', (tester) async {
    final api = FakeApi(
      graphAnswer: const Graph(
        nodes: [
          Entity(id: 'h1', type: 'host', label: 'alpha'),
          Entity(id: 'h2', type: 'host', label: 'beta'),
          Entity(id: 'h3', type: 'host', label: 'gamma'),
        ],
        edges: [
          Relation(from: 'h1', to: 'h2', kind: 'talked_to'),
          Relation(from: 'h2', to: 'h3', kind: 'talked_to'),
        ],
      ),
    );
    await tester.pumpWidget(host(GraphView(api: api, query: '')));
    await tester.pumpAndSettle();

    for (final label in ['alpha', 'beta', 'gamma']) {
      expect(find.text(label), findsOneWidget);
    }
    final painter = tester.widget<CustomPaint>(find.byKey(const ValueKey('graph-edges'))).painter! as GraphEdgePainter;
    expect(painter.edges, hasLength(2));
  });

  testWidgets('the graph caps its nodes and offers the rest', (tester) async {
    final api = FakeApi(
      graphAnswer: Graph(
        nodes: [for (var i = 0; i < 6; i++) Entity(id: 'n$i', type: 'host', label: 'n$i')],
      ),
    );
    await tester.pumpWidget(host(GraphView(api: api, query: '', cap: 4)));
    await tester.pumpAndSettle();
    expect(find.text('n3'), findsOneWidget);
    expect(find.text('n4'), findsNothing);
    await tester.tap(find.text('Show 2 more'));
    await tester.pumpAndSettle();
    expect(find.text('n5'), findsOneWidget);
  });
}
