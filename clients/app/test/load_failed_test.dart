import 'package:areyto_app/api/api.dart';
import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/layout_store.dart';
import 'package:areyto_app/player/browser.dart';
import 'package:areyto_app/sections/home.dart';
import 'package:areyto_app/sections/library.dart';
import 'package:areyto_app/sections/search.dart';
import 'package:areyto_app/strings.dart';
import 'package:areyto_app/views/graph.dart';
import 'package:areyto_app/views/list.dart';
import 'package:areyto_app/views/map.dart';
import 'package:areyto_app/views/timeline.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/fake_api.dart';

Widget host(Widget child) => MaterialApp(home: Scaffold(body: child));

/// What an exception says, which no screen may.
const String raw = 'ClientException: socket 10.0.0.9';
const ApiRefusal broken = ApiRefusal(500, raw);
const ApiRefusal unreached = ApiRefusal(0, raw);

final Finder again = find.byKey(const ValueKey('try-again'));

void window(WidgetTester tester, [Size size = const Size(390, 844)]) {
  tester.view.physicalSize = size;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
}

void main() {
  testWidgets('a first page that fails keeps the header, says why in words and can be tried again', (tester) async {
    window(tester);
    final api = FakeApi(views: const ['card', 'list'])..refuse = (_) => unreached;
    await tester.pumpWidget(
      host(LibrarySection(api: api, layout: MemoryLayoutStore(), section: 'all', title: 'All of it')),
    );
    await tester.pumpAndSettle();
    expect(find.text('All of it'), findsOneWidget);
    expect(find.byKey(const ValueKey('sort-filter')), findsOneWidget);
    expect(find.textContaining('ClientException'), findsNothing);
    api.refuse = null;
    await tester.tap(again);
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('card:a')), findsOneWidget);
    expect(again, findsNothing);
  });

  testWidgets('a filter whose answer fails can be taken off', (tester) async {
    window(tester, const Size(1440, 900));
    final api = FakeApi(
      views: const ['card'],
      counts: const [FacetCount(facet: 'year', value: '1999', count: 2)],
    )..refuse = (call) => call.contains('year:') ? broken : null;
    await tester.pumpWidget(
      host(LibrarySection(api: api, layout: MemoryLayoutStore({'filters': 'shown'}), section: 'all')),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('facet:year:1999')));
    await tester.pumpAndSettle();
    expect(again, findsOneWidget);
    expect(find.byKey(const ValueKey('card:a')), findsNothing, reason: 'not the answer to what is picked');
    expect(find.textContaining('ClientException'), findsNothing);
    await tester.tap(find.byKey(const ValueKey('facet:year:1999')));
    await tester.pumpAndSettle();
    expect(again, findsNothing);
    expect(find.byKey(const ValueKey('card:a')), findsOneWidget);
  });

  testWidgets('a later reading that fails keeps what is shown, says so and can be asked again', (tester) async {
    window(tester);
    final api = FakeApi(views: const ['card']);
    await tester.pumpWidget(
      host(LibrarySection(api: api, layout: MemoryLayoutStore(), section: 'all', onOpen: (_, {among = const []}) {})),
    );
    await tester.pumpAndSettle();
    api.refuse = (_) => unreached;
    await tester.tap(find.byKey(const ValueKey('card:a')));
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('card:a')), findsOneWidget);
    expect(again, findsOneWidget);
    expect(find.textContaining('ClientException'), findsNothing);
    api.refuse = null;
    await tester.tap(again);
    await tester.pumpAndSettle();
    expect(again, findsNothing);
  });

  for (final (view, type) in const [('card', Scrollable), ('list', Scrollable)]) {
    testWidgets('$view: a next page that fails puts Try again where it would be, and waits for it', (tester) async {
      window(tester);
      final api = FakeApi(views: const ['card', 'list'], items: [for (var i = 0; i < 150; i++) fakeItem('i$i', 'even')])
        ..refuse = (call) => call.endsWith('@100') ? broken : null;
      await tester.pumpWidget(
        host(LibrarySection(api: api, layout: MemoryLayoutStore({'view:all': view}), section: 'all')),
      );
      await tester.pumpAndSettle();
      for (var i = 0; i < 40; i++) {
        await tester.drag(find.byType(type).first, const Offset(0, -900));
        await tester.pumpAndSettle();
      }
      expect(again.hitTestable(), findsOneWidget, reason: 'at the end of what is loaded');
      expect(api.pages.where((p) => p.$2 == 100), hasLength(1), reason: 'scrolling does not ask again');
      if (view == 'list') expect(find.byType(ItemListView), findsOneWidget);
      api.refuse = null;
      await tester.tap(again);
      await tester.pumpAndSettle();
      expect(api.pages.where((p) => p.$2 == 100), hasLength(2));
      expect(again, findsNothing);
      expect(find.text('150'), findsOneWidget);
    });
  }

  testWidgets('search says a failure in words and can be tried again', (tester) async {
    final api = FakeApi()..refuse = (_) => unreached;
    await tester.pumpWidget(
      MaterialApp(
        home: SearchPage(api: api, types: Future.value(fakeCatalog), text: 'a'),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text(strings.noResults), findsNothing);
    expect(find.textContaining('ClientException'), findsNothing);
    api.refuse = null;
    await tester.tap(again);
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('card:a')), findsOneWidget);
  });

  testWidgets('the timeline, the graph, the map and the home say a failure in words, with Try again', (tester) async {
    final api = FakeApi()..refuse = (_) => broken;
    Future<void> check(Widget view, Finder retry) async {
      await tester.pumpWidget(host(view));
      await tester.pumpAndSettle();
      expect(find.textContaining('ClientException'), findsNothing, reason: '$view');
      expect(retry, findsOneWidget, reason: '$view');
    }

    await check(TimelineView(api: api, query: ''), again);
    api.refuse = null;
    await tester.tap(again);
    await tester.pumpAndSettle();
    expect(again, findsNothing, reason: 'the timeline read again');
    api.refuse = (_) => broken;
    await check(GraphView(api: api, query: ''), again);
    await check(MapView(api: _NoMap(), query: ''), find.byKey(const ValueKey('map:retry')));
    await check(HomeSection(api: api, libraries: const [], types: Future.value(fakeCatalog)), again);
  });

  testWidgets('a container whose parts cannot be read says so, not that it is empty', (tester) async {
    final api = FakeApi()..refuse = (_) => unreached;
    api.partLists['c'] = [fakeItem('p', 'tall', title: 'A part')];
    await tester.pumpWidget(host(PartsBrowser(item: fakeItem('c', 'even'), api: api)));
    await tester.pumpAndSettle();
    expect(find.text(strings.empty), findsNothing);
    api.refuse = null;
    await tester.tap(again);
    await tester.pumpAndSettle();
    expect(find.text('A part'), findsOneWidget);
  });
}

/// A node whose map cannot be read.
class _NoMap extends FakeApi {
  @override
  Future<MapAnswer> map({String query = '', required int zoom, String? box}) async => throw broken;
}
