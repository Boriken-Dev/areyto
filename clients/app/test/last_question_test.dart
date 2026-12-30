import 'dart:async';

import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/layout_store.dart';
import 'package:areyto_app/sections/item.dart';
import 'package:areyto_app/sections/library.dart';
import 'package:areyto_app/sections/search.dart';
import 'package:areyto_app/targets/registry.dart';
import 'package:areyto_app/views/graph.dart';
import 'package:areyto_app/views/map.dart';
import 'package:areyto_app/views/timeline.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/fake_api.dart';

/// The answers of a fake node held back until the test lets each go.
class Held {
  Held(FakeApi api) {
    api.answerAfter = (call) => holds?.call(call) ?? false ? (waiting[call] = Completer<void>()).future : null;
  }

  /// Which calls are held.
  bool Function(String call)? holds;

  final Map<String, Completer<void>> waiting = {};

  /// Lets go the held call whose name has [part] in it.
  void release(String part) {
    final call = waiting.keys.singleWhere((c) => c.contains(part));
    waiting.remove(call)!.complete();
  }
}

Widget host(Widget child) => MaterialApp(home: Scaffold(body: child));

void window(WidgetTester tester, Size size) {
  tester.view.physicalSize = size;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
}

Future<void> settle(WidgetTester tester) async {
  for (var i = 0; i < 4; i++) {
    await tester.pump(const Duration(milliseconds: 100));
  }
}

const List<FacetCount> years = [
  FacetCount(facet: 'year', value: '1999', count: 2),
  FacetCount(facet: 'year', value: '2000', count: 3),
];

/// A section of a wide window with its filters beside it, whose items say which filters they answer.
Future<(FakeApi, Held)> showFiltered(WidgetTester tester, {List<Item>? items}) async {
  window(tester, const Size(1440, 900));
  final api = FakeApi(views: const ['card', 'list'], counts: years, items: items);
  api.itemsOf = (query) {
    final first = query.contains('year:1999'), second = query.contains('year:2000');
    if (first && second) return [fakeItem('both', 'tall')];
    if (first) return [fakeItem('first', 'tall')];
    return null;
  };
  final held = Held(api);
  await tester.pumpWidget(
    host(LibrarySection(api: api, layout: MemoryLayoutStore({'filters': 'shown'}), section: 'all')),
  );
  await tester.pumpAndSettle();
  return (api, held);
}

Finder card(String ref) => find.byKey(ValueKey('card:$ref'));

Future<void> pick(WidgetTester tester, String year) async {
  await tester.tap(find.byKey(ValueKey('facet:year:$year')));
  await tester.pump();
}

void main() {
  testWidgets('two quick picks: the answer of the first, coming last, is not shown, and it is given up', (
    tester,
  ) async {
    final (api, held) = await showFiltered(tester);
    held.holds = (call) => call.startsWith('items ');
    await pick(tester, '1999');
    await pick(tester, '2000');
    held.release('year:2000');
    await settle(tester);
    expect(card('both'), findsOneWidget);
    held.release('items year:1999@');
    await settle(tester);
    expect(card('both'), findsOneWidget, reason: 'the last question stands');
    expect(card('first'), findsNothing);
    expect(api.cancelled, contains('items year:1999@0'));
  });

  testWidgets('a next page asked before a filter changed is not added to the new list, and is given up', (
    tester,
  ) async {
    final (api, held) = await showFiltered(tester, items: [for (var i = 0; i < 230; i++) fakeItem('i$i', 'even')]);
    held.holds = (call) => call.endsWith('@100');
    for (var i = 0; i < 30 && !held.waiting.keys.any((c) => c.endsWith('@100')); i++) {
      await tester.drag(find.byType(Scrollable).first, const Offset(0, -900));
      await tester.pump();
    }
    await pick(tester, '1999');
    await settle(tester);
    held.release('@100');
    await settle(tester);
    expect(card('first'), findsOneWidget);
    expect(find.text('1'), findsWidgets);
    expect(card('i100'), findsNothing);
    expect(card('i0'), findsNothing);
    expect(api.cancelled, contains('items -parent:exists@100'));
  });

  testWidgets('no next page is asked for a question whose first page has not come', (tester) async {
    final (api, held) = await showFiltered(tester, items: [for (var i = 0; i < 230; i++) fakeItem('i$i', 'even')]);
    api.itemsOf = null;
    held.holds = (call) => call.contains('year:') && call.endsWith('@0');
    await pick(tester, '1999');
    for (var i = 0; i < 30; i++) {
      await tester.drag(find.byType(Scrollable).first, const Offset(0, -900));
      await tester.pump();
    }
    expect(api.pages.where((p) => p.$2 > 0), isEmpty);
  });

  testWidgets('search: an earlier text is given up, and clearing the field stops the text still to be asked', (
    tester,
  ) async {
    final api = FakeApi()
      ..itemsOf = (query) => switch (query) {
        'a' => [fakeItem('older', 'tall')],
        'ab' => [fakeItem('newer', 'tall')],
        _ => null,
      };
    final held = Held(api)..holds = (_) => true;
    await tester.pumpWidget(
      MaterialApp(
        home: SearchPage(api: api, types: Future.value(fakeCatalog)),
      ),
    );
    await tester.enterText(find.byKey(const ValueKey('search-field')), 'a');
    await tester.pump(const Duration(milliseconds: 400));
    await tester.enterText(find.byKey(const ValueKey('search-field')), 'ab');
    await tester.pump(const Duration(milliseconds: 400));
    expect(api.cancelled, ['items a@0']);
    held.release('ab@');
    await settle(tester);
    held.release('a@');
    await settle(tester);
    expect(card('newer'), findsOneWidget, reason: 'the last text stands');
    expect(card('older'), findsNothing);

    await tester.enterText(find.byKey(const ValueKey('search-field')), 'abc');
    await tester.pump(const Duration(milliseconds: 100));
    await tester.tap(find.byIcon(Icons.close));
    held.holds = null;
    await tester.pump(const Duration(milliseconds: 400));
    await settle(tester);
    expect(api.pages.map((p) => p.$1), isNot(contains('abc')));
    expect(card('newer'), findsNothing);
  });

  testWidgets('timeline: an answer for the query before does not take the place of the new one', (tester) async {
    final api = FakeApi()
      ..timelineOf = (query) => Timeline(
        unit: 'year',
        buckets: [Bucket(label: query, count: 1)],
      );
    final held = Held(api)..holds = (_) => true;
    await tester.pumpWidget(host(TimelineView(api: api, query: 'old')));
    await tester.pumpWidget(host(TimelineView(api: api, query: 'new')));
    held.release('new');
    await settle(tester);
    held.release('old');
    await settle(tester);
    expect(find.byKey(const ValueKey('bucket:new')), findsOneWidget);
    expect(find.byKey(const ValueKey('bucket:old')), findsNothing);
  });

  testWidgets('graph: an answer for the query before does not take the place of the new one', (tester) async {
    final api = FakeApi()
      ..graphOf = (query) => Graph(
        nodes: [Entity(id: query, type: 'host', label: query)],
      );
    final held = Held(api)..holds = (_) => true;
    await tester.pumpWidget(host(GraphView(api: api, query: 'old')));
    await tester.pumpWidget(host(GraphView(api: api, query: 'new')));
    held.release('new');
    await settle(tester);
    held.release('old');
    await settle(tester);
    expect(find.byKey(const ValueKey('node:new')), findsOneWidget);
    expect(find.byKey(const ValueKey('node:old')), findsNothing);
  });

  testWidgets('map: a place tapped before the query changed does not open its item', (tester) async {
    final api = FakeApi(
      items: [fakeItem('a', 'tall')],
      mapAnswer: const MapAnswer(zoom: 2, clusters: [Cluster(count: 1, lat: 18.4, lon: -66.1, x: 1, y: 2)]),
    );
    final held = Held(api);
    final opened = <String>[];
    Widget map(String query) => host(MapView(api: api, query: query, onOpen: (item, _) => opened.add(item.ref)));
    await tester.pumpWidget(map(''));
    await tester.pumpAndSettle();
    held.holds = (call) => call.startsWith('items ');
    await tester.tap(find.byKey(const ValueKey('cluster:1:2')));
    await tester.pump();
    await tester.pumpWidget(map('year:1999'));
    await settle(tester);
    held.release('items ');
    await tester.pumpAndSettle();
    expect(opened, isEmpty);
  });

  testWidgets('item page: a reading asked before a choice does not undo what the choice changed', (tester) async {
    window(tester, const Size(800, 1280));
    final old = fakeItem('x', 'tall', title: 'Before');
    final api = FakeApi(items: [old]);
    api.matchAnswers['x'] = const ItemMatches(
      mayChoose: true,
      matches: [
        ItemMatch(
          provider: 'p',
          state: 'pending',
          candidates: [MatchCandidate(key: 'k', title: 'The one', confidence: 80)],
        ),
      ],
    );
    final held = Held(api)..holds = (call) => call == 'item x';
    await tester.pumpWidget(
      MaterialApp(
        home: ItemPage(item: old, api: api, registry: TargetRegistry.standard(), catalog: fakeCatalog),
      ),
    );
    await tester.pump();
    await tester.pump();
    final first = held.waiting.remove('item x')!;
    held.holds = null;
    api.itemList[0] = fakeItem('x', 'tall', title: 'After');
    await tester.ensureVisible(find.byKey(const ValueKey('candidate:p:0')));
    await tester.tap(find.byKey(const ValueKey('candidate:p:0')));
    await settle(tester);
    expect(find.text('After'), findsOneWidget);
    first.complete();
    await settle(tester);
    expect(find.text('After'), findsOneWidget);
    expect(find.text('Before'), findsNothing);
  });

  testWidgets('the filter sheet of a narrow window shows it is being asked, then the new counts', (tester) async {
    window(tester, const Size(390, 844));
    final api = FakeApi(views: const ['card'], counts: years);
    api.countsOf = (query) =>
        query.contains('year:1999') ? const [FacetCount(facet: 'year', value: '1999', count: 2)] : null;
    final held = Held(api);
    await tester.pumpWidget(host(LibrarySection(api: api, layout: MemoryLayoutStore(), section: 'all')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('sort-filter')));
    await tester.pumpAndSettle();
    held.holds = (call) => call.startsWith('items ');
    await pick(tester, '1999');
    await settle(tester);
    expect(find.byKey(const ValueKey('filters-asking')), findsOneWidget);
    held.release('year:1999');
    await settle(tester);
    expect(find.byKey(const ValueKey('filters-asking')), findsNothing);
    expect(find.byKey(const ValueKey('facet:year:1999')), findsOneWidget);
    expect(find.byKey(const ValueKey('facet:year:2000')), findsNothing, reason: 'the counts of the answer');
  });
}
