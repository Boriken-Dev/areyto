import 'dart:convert';
import 'dart:typed_data';

import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/strings.dart';
import 'package:areyto_app/theme.dart';
import 'package:areyto_app/views/map.dart';
import 'package:flutter_map/flutter_map.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/fake_api.dart';

Widget host(Widget child) => MaterialApp(
  theme: mediaTheme(),
  home: Scaffold(body: SizedBox(width: 800, height: 600, child: child)),
);

/// A one-pixel PNG.
final Uint8List pixel = base64Decode(
  'iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNkYAAAAAYAAjCB0C8AAAAASUVORK5CYII=',
);

/// Tiles from memory: a pixel each, or bytes that are no picture; counts what it was asked.
class MemoryTiles extends TileProvider {
  MemoryTiles({required this.fail});

  bool fail;
  int asked = 0;

  /// The zooms of the tiles asked for.
  final Set<int> zooms = {};

  @override
  ImageProvider getImage(TileCoordinates coordinates, TileLayer options) {
    asked++;
    zooms.add(coordinates.z);
    // New bytes each time, so no cached outcome stands in for asking.
    return MemoryImage(fail ? Uint8List.fromList([1, 2, 3, asked]) : Uint8List.fromList(pixel));
  }
}

const osm = TileSet(
  set: 'areyto_tiles_xyz',
  title: 'OpenStreetMap',
  maxZoom: 19,
  attribution: '© OpenStreetMap contributors',
  copyright: 'https://www.openstreetmap.org/copyright',
);

const places = MapAnswer(zoom: 2, clusters: [Cluster(count: 5, lat: 18.4, lon: -66.1, x: 1, y: 2)]);

/// A node whose places answer a moment after its tile sets.
class LatePlaces extends FakeApi {
  LatePlaces() : super(mapAnswer: places, tiles: [osm]);

  @override
  Future<MapAnswer> map({String query = '', required int zoom, String? box}) async {
    await Future<void>.delayed(const Duration(milliseconds: 300));
    return super.map(query: query, zoom: zoom, box: box);
  }
}

/// Lets the tiles decode, which happens outside the test's fake time.
Future<void> settleTiles(WidgetTester tester) async {
  for (var i = 0; i < 3; i++) {
    await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 100)));
    await tester.pump();
  }
}

void main() {
  testWidgets('with no tile set the map says so in a line, and draws the places on a plain background', (tester) async {
    await tester.pumpWidget(
      host(
        MapView(
          api: FakeApi(mapAnswer: places),
          query: '',
        ),
      ),
    );
    await tester.pumpAndSettle();

    expect(find.text(strings.mapNoTiles), findsOneWidget);
    expect(find.byType(TileLayer), findsNothing);
    expect(find.byKey(const ValueKey('cluster:1:2')), findsOneWidget);
  });

  testWidgets('the credit reads over the tiles on a plate of its own and links the set\'s copyright page', (
    tester,
  ) async {
    final tiles = MemoryTiles(fail: false);
    await tester.pumpWidget(
      host(
        MapView(
          api: FakeApi(mapAnswer: places, tiles: [osm]),
          query: '',
          tileProvider: tiles,
        ),
      ),
    );
    await tester.pumpAndSettle();
    await settleTiles(tester);

    final plate = tester.widget<Material>(find.byKey(const ValueKey('map:credit')));
    expect(plate.color!.a, greaterThan(0.8), reason: 'opaque enough to read over any tile');
    expect(find.text('© OpenStreetMap contributors'), findsOneWidget);
    final link = tester.getSemantics(
      find.descendant(of: find.byKey(const ValueKey('map:credit')), matching: find.byType(Semantics)).first,
    );
    expect(link.flagsCollection.isLink, isTrue);
    expect(link.label, strings.mapCredit('© OpenStreetMap contributors'));
    expect(find.byKey(const ValueKey('map:line')), findsNothing);
  });

  testWidgets('a credit with no copyright page is plain text', (tester) async {
    const own = TileSet(set: 'areyto_tiles_pmtiles', title: 'Mine', attribution: '© me', offline: true);
    await tester.pumpWidget(
      host(
        MapView(
          api: FakeApi(mapAnswer: places, tiles: [own]),
          query: '',
          tileProvider: MemoryTiles(fail: false),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('© me'), findsOneWidget);
    expect(find.descendant(of: find.byKey(const ValueKey('map:credit')), matching: find.byType(InkWell)), findsNothing);
  });

  testWidgets('the tiles are dimmed for the dark theme and the places over them are not', (tester) async {
    final tiles = MemoryTiles(fail: false);
    await tester.pumpWidget(
      host(
        MapView(
          api: FakeApi(mapAnswer: places, tiles: [osm]),
          query: '',
          tileProvider: tiles,
        ),
      ),
    );
    await tester.pumpAndSettle();
    await settleTiles(tester);

    expect(tiles.asked, greaterThan(0));
    expect(find.byKey(const ValueKey('map:line')), findsNothing, reason: 'the tiles answered');
    // Nothing beyond the view is asked for.
    expect(tester.widget<TileLayer>(find.byType(TileLayer)).panBuffer, 0);
    final dimmed = find.descendant(of: find.byType(TileLayer), matching: find.byType(ColorFiltered));
    expect(dimmed, findsWidgets);
    final cluster = find.byKey(const ValueKey('cluster:1:2'));
    expect(find.ancestor(of: cluster, matching: find.byType(ColorFiltered)), findsNothing);
    expect(find.ancestor(of: cluster, matching: find.byType(TileLayer)), findsNothing);
  });

  testWidgets('no tile is asked for the view before the first one is fitted to the places', (tester) async {
    final tiles = MemoryTiles(fail: false);
    await tester.pumpWidget(host(MapView(api: LatePlaces(), query: '', tileProvider: tiles)));
    // The tile set is known at once; the places come a moment later, as over a network.
    await tester.pump(const Duration(milliseconds: 100));
    await tester.pump(const Duration(milliseconds: 300));
    // Asked again for the view they are fitted to.
    await tester.pump(const Duration(milliseconds: 300));
    await tester.pumpAndSettle();
    await settleTiles(tester);

    // One place: the first view is at zoom 8 around it; the world at zoom 2 it starts from is never asked for.
    expect(tiles.asked, greaterThan(0));
    expect(tiles.zooms, {8});
  });

  testWidgets('when no tile answers the map says so, and the failed tiles are asked again on the next move', (
    tester,
  ) async {
    final tiles = MemoryTiles(fail: true);
    await tester.pumpWidget(
      host(
        MapView(
          api: FakeApi(mapAnswer: places, tiles: [osm]),
          query: '',
          tileProvider: tiles,
        ),
      ),
    );
    await tester.pumpAndSettle();
    await settleTiles(tester);

    expect(find.text(strings.mapTilesFailed), findsOneWidget);
    final first = tiles.asked;
    expect(first, greaterThan(0));

    // The service is back: a move asks again for the tiles that failed.
    tiles.fail = false;
    await tester.drag(find.byType(FlutterMap), const Offset(60, 0));
    await tester.pumpAndSettle();
    await settleTiles(tester);
    expect(tiles.asked, greaterThanOrEqualTo(2 * first), reason: 'every tile that failed was asked again');
    expect(find.text(strings.mapTilesFailed), findsNothing);
  });

  test('a tile set reads its credit, copyright page and whether it needs the network', () {
    final set = TileSet.of({
      'set': 'areyto_tiles_xyz',
      'title': 'OpenStreetMap',
      'max_zoom': 19,
      'attribution': '© OpenStreetMap contributors',
      'copyright': 'https://www.openstreetmap.org/copyright',
      'offline': false,
    });
    expect(set.copyright, 'https://www.openstreetmap.org/copyright');
    expect(set.offline, isFalse);
    expect(set.maxZoom, 19);
    expect(TileSet.of({'set': 'x', 'offline': true}).copyright, isNull);
  });
}
