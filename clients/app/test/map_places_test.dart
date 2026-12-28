import 'package:areyto_app/api/api.dart';
import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/strings.dart';
import 'package:areyto_app/views/map.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:latlong2/latlong.dart';
import 'package:material_ui/material_ui.dart';

import 'support/fake_api.dart';

Widget host(Widget child, {double width = 800}) => MaterialApp(
  home: Scaffold(
    body: Center(
      child: SizedBox(width: width, height: 600, child: child),
    ),
  ),
);

const one = Cluster(count: 1, lat: 18.4, lon: -66.1, x: 1, y: 2);
const many = Cluster(count: 130, lat: 18.4, lon: -66.1, x: 1, y: 2);

/// A node whose map answers as [answers] says, in turn; the last one stands for the rest.
class TurnsApi extends FakeApi {
  TurnsApi(this.answers, {super.items});

  final List<Object> answers;
  int maps = 0;
  final List<int> zooms = [];

  /// How many item pages fail before one answers.
  int failItems = 0;

  @override
  Future<MapAnswer> map({String query = '', required int zoom, String? box}) async {
    zooms.add(zoom);
    final answer = answers[maps < answers.length ? maps : answers.length - 1];
    maps++;
    if (answer is ApiRefusal) throw answer;
    return answer as MapAnswer;
  }

  @override
  Future<ItemsPage> items({
    String query = '',
    int offset = 0,
    int limit = 100,
    String sort = '',
    bool counts = false,
    Future<void>? cancel,
  }) async {
    if (failItems > 0) {
      failItems--;
      throw const ApiRefusal(0, 'Failed to fetch');
    }
    return super.items(query: query, offset: offset, limit: limit, sort: sort, counts: counts, cancel: cancel);
  }
}

void main() {
  final cluster = find.byKey(const ValueKey('cluster:1:2'));

  test('a place is the cell of the grid the node counted it in', () {
    // Four cells a side: 90 degrees of longitude, 45 of latitude.
    expect(placeTerm(one, 2), 'place:within:-90.0,0.0,0.0,45.0');
    // The cell the node gave for a photo at 18.23925, -66.05254 at zoom 15.
    final sides = placeTerm(
      const Cluster(count: 1, lat: 0, lon: 0, x: 10371, y: 19704),
      15,
    ).split(':').last.split(',').map(double.parse).toList();
    expect(sides[0] <= -66.0525406 && -66.0525406 <= sides[2], isTrue);
    expect(sides[1] <= 18.2392507 && 18.2392507 <= sides[3], isTrue);
  });

  testWidgets('a place with one item opens it, with no panel', (tester) async {
    final api = TurnsApi(
      [
        const MapAnswer(zoom: 2, clusters: [one]),
      ],
      items: [fakeItem('a', 'even')],
    );
    final opened = <String>[];
    await tester.pumpWidget(
      host(MapView(api: api, query: 'library:photos', onOpen: (item, among) => opened.add(item.ref))),
    );
    await tester.pumpAndSettle();
    await tester.tap(cluster);
    await tester.pumpAndSettle();

    expect(opened, ['a']);
    expect(api.asked.last, 'items library:photos place:within:-90.0,0.0,0.0,45.0');
    expect(find.byKey(const ValueKey('place-items')), findsNothing);
  });

  testWidgets('a place with more shows them all, page by page, and the map does not move', (tester) async {
    final api = TurnsApi(
      [
        const MapAnswer(zoom: 2, clusters: [many]),
      ],
      items: [for (var i = 0; i < 130; i++) fakeItem('p$i', 'even')],
    );
    final opened = <(String, int)>[];
    await tester.pumpWidget(
      host(
        MapView(
          api: api,
          query: 'library:photos',
          catalog: fakeCatalog,
          onOpen: (item, among) => opened.add((item.ref, among.length)),
        ),
      ),
    );
    await tester.pumpAndSettle();
    final camera = MapCamera.of(tester.element(find.byType(MarkerLayer)));
    final (center, zoom, asked) = (camera.center, camera.zoom, api.maps);

    await tester.tap(cluster);
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 50));
    expect(find.text(strings.mapItemsHere(130)), findsOneWidget);
    await tester.tap(find.byKey(const ValueKey('card:p0')));
    expect(opened, [('p0', 100)]);

    await tester.drag(find.byKey(const ValueKey('card:p0')), const Offset(0, -20000));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 50));
    expect(api.pages.last, ('library:photos place:within:-90.0,0.0,0.0,45.0', 100));

    final after = MapCamera.of(tester.element(find.byType(MarkerLayer)));
    expect((after.center, after.zoom, api.maps), (center, zoom, asked));
    await tester.tap(find.byKey(const ValueKey('place-close')));
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('place-items')), findsNothing);
    expect(cluster, findsOneWidget);
  });

  testWidgets('the panel is beside a wide map and under a narrow one', (tester) async {
    for (final (width, beside) in [(800.0, true), (400.0, false)]) {
      final api = TurnsApi([
        const MapAnswer(zoom: 2, clusters: [many]),
      ]);
      await tester.pumpWidget(
        host(
          MapView(key: ValueKey(width), api: api, query: '', catalog: fakeCatalog),
          width: width,
        ),
      );
      await tester.pumpAndSettle();
      await tester.tap(cluster);
      await tester.pumpAndSettle();
      final map = tester.getRect(find.byType(FlutterMap));
      final panel = tester.getRect(find.byKey(const ValueKey('place-items')));
      expect(beside ? panel.left >= map.right : panel.top >= map.bottom, isTrue, reason: '$width');
    }
  });

  testWidgets('an answer that does not come leaves the places drawn, and is asked for again', (tester) async {
    final api = TurnsApi([
      // The whole set, then the view it is fitted to.
      const MapAnswer(zoom: 2, clusters: [one]),
      const MapAnswer(zoom: 2, clusters: [one]),
      const ApiRefusal(0, 'ClientException: Failed to fetch'),
      const MapAnswer(zoom: 3, clusters: [one]),
    ]);
    await tester.pumpWidget(host(MapView(api: api, query: '')));
    await tester.pumpAndSettle();
    await tester.drag(find.byType(FlutterMap), const Offset(60, 0));
    await tester.pump(const Duration(milliseconds: 100));

    expect(api.maps, 3);
    expect(cluster, findsOneWidget);
    expect(find.text(strings.mapPlacesFailed), findsOneWidget);
    expect(find.textContaining('ClientException'), findsNothing);

    await tester.pump(const Duration(seconds: 1));
    await tester.pumpAndSettle();
    expect(api.maps, 4);
    expect(find.text(strings.mapPlacesFailed), findsNothing);
  });

  testWidgets('a refusal is not asked again by itself, and a first answer that never comes offers to', (tester) async {
    final refused = TurnsApi([
      const MapAnswer(zoom: 2, clusters: [one]),
      const MapAnswer(zoom: 2, clusters: [one]),
      const ApiRefusal(400, 'no'),
    ]);
    await tester.pumpWidget(host(MapView(api: refused, query: '')));
    await tester.pumpAndSettle();
    await tester.drag(find.byType(FlutterMap), const Offset(60, 0));
    await tester.pump(const Duration(seconds: 30));
    expect(refused.maps, 3);

    final gone = TurnsApi([
      for (var i = 0; i < 4; i++) const ApiRefusal(0, 'Failed to fetch'),
      const MapAnswer(zoom: 2, clusters: [one]),
    ]);
    await tester.pumpWidget(host(MapView(key: const ValueKey('gone'), api: gone, query: '')));
    for (var i = 0; i < 20; i++) {
      await tester.pump(const Duration(seconds: 1));
    }
    expect(gone.maps, 4);
    await tester.tap(find.byKey(const ValueKey('map:retry')));
    await tester.pumpAndSettle();
    expect(cluster, findsOneWidget);
  });

  testWidgets('the first view asks for the places as it groups them', (tester) async {
    final api = TurnsApi([
      const MapAnswer(
        zoom: 8,
        clusters: [
          Cluster(count: 3, lat: 18.4, lon: -66.1, x: 1, y: 2),
          Cluster(count: 1, lat: 40.7, lon: -74.0, x: 1, y: 3),
        ],
      ),
    ]);
    await tester.pumpWidget(host(MapView(api: api, query: '')));
    await tester.pumpAndSettle();
    final camera = MapCamera.of(tester.element(find.byType(MarkerLayer)));
    expect(api.zooms, [8, camera.zoom.round()]);
    expect(camera.zoom, lessThan(8));
  });

  testWidgets('no zoom past what the node groups by is asked for', (tester) async {
    final api = TurnsApi([
      const MapAnswer(zoom: 2, clusters: [one]),
    ]);
    await tester.pumpWidget(host(MapView(api: api, query: '')));
    await tester.pumpAndSettle();
    MapController.of(tester.element(find.byType(MarkerLayer))).move(const LatLng(18.4, -66.1), 25);
    await tester.drag(find.byType(FlutterMap), const Offset(60, 0));
    await tester.pumpAndSettle();
    expect(api.zooms.length, greaterThan(1));
    expect(api.zooms.every((z) => z <= 20), isTrue, reason: '${api.zooms}');
  });

  testWidgets('a place that could not be read says so, and opens when tapped again', (tester) async {
    final api = TurnsApi(
      [
        const MapAnswer(zoom: 2, clusters: [one]),
      ],
      items: [fakeItem('a', 'even')],
    )..failItems = 1;
    final opened = <String>[];
    await tester.pumpWidget(host(MapView(api: api, query: '', onOpen: (item, _) => opened.add(item.ref))));
    await tester.pumpAndSettle();
    await tester.tap(cluster);
    await tester.pumpAndSettle();
    expect(find.text(strings.mapPlaceFailed), findsOneWidget);
    await tester.tap(cluster);
    await tester.pumpAndSettle();
    expect(opened, ['a']);
    expect(find.text(strings.mapPlaceFailed), findsNothing);
  });
}
