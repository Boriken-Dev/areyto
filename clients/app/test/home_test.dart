import 'dart:async';

import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/sections/home.dart';
import 'package:areyto_app/strings.dart';
import 'package:areyto_app/theme.dart';
import 'package:areyto_app/views/artwork.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/fake_api.dart';

const LibraryInfo one = LibraryInfo(id: 'one', name: 'One', contentTypes: ['kit']);

/// A [FakeApi] whose pages wait for [gate].
class SlowApi extends FakeApi {
  SlowApi({super.items});

  final Completer<void> gate = Completer();

  @override
  Future<ItemsPage> items({String query = '', int offset = 0, int limit = 100}) async {
    await gate.future;
    return super.items(query: query, offset: offset, limit: limit);
  }
}

Future<void> show(WidgetTester tester, Widget child, {Size size = const Size(390, 844)}) async {
  tester.view.physicalSize = size;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    MaterialApp(
      theme: mediaTheme(),
      home: Scaffold(body: child),
    ),
  );
}

/// The addresses of the node's pictures on screen.
List<String> pictures(WidgetTester tester) => [
  for (final image in tester.widgetList<Image>(find.byType(Image)))
    if (image.image case final NetworkImage n) n.url,
];

void main() {
  final stream = const Shape(temporality: 'recorded', structure: 'stream', stream: StreamShape(durationMs: 60000));

  test('what is gone on with is what was begun and not finished, the latest first', () {
    final items = [
      fakeItem('new', 'tall'),
      fakeItem(
        'half',
        'broad',
        shape: stream,
        state: const UserState(positionMs: 30000, lastPlayed: '2026-12-01'),
      ),
      fakeItem(
        'late',
        'broad',
        shape: stream,
        state: const UserState(positionMs: 1000, lastPlayed: '2026-12-20'),
      ),
      fakeItem(
        'done',
        'broad',
        shape: stream,
        state: const UserState(positionMs: 60000, lastPlayed: '2026-12-21'),
      ),
    ];
    expect(goingOn([...items, ...items]).map((i) => i.ref), ['late', 'half']);
  });

  testWidgets('the home shows card-shaped places while it loads, never a spinner', (tester) async {
    final api = SlowApi();
    await show(tester, HomeSection(api: api, libraries: const [one], types: Future.value(fakeCatalog)));
    await tester.pump();
    expect(find.byKey(const ValueKey('hero-skeleton')), findsOneWidget);
    expect(find.byKey(const ValueKey('card-skeleton')), findsWidgets);
    expect(find.byType(CircularProgressIndicator), findsNothing);
    api.gate.complete();
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('hero-skeleton')), findsNothing);
  });

  testWidgets('the hero is an item with a backdrop; rows go on with what was begun, then each library', (tester) async {
    final api = FakeApi(
      items: [
        fakeItem('a', 'tall', art: const ['poster']),
        fakeItem('b', 'broad', shape: stream, art: const ['backdrop', 'poster'], title: 'Wide one'),
        fakeItem('c', 'even'),
      ],
    );
    api.states['a'] = const UserState(positionMs: 5000);
    final opened = <String>[];
    await show(
      tester,
      HomeSection(api: api, libraries: const [one], types: Future.value(fakeCatalog), onOpen: (i, {among = const []}) => opened.add(i.ref)),
    );
    await tester.pumpAndSettle();

    expect(find.byKey(const ValueKey('hero:b')), findsOneWidget);
    expect(find.text(strings.continueRow), findsOneWidget);
    expect(find.byKey(const ValueKey('row:continue')), findsOneWidget);
    expect(find.byKey(const ValueKey('row:library:one')), findsOneWidget);
    expect(pictures(tester), contains(startsWith('http://node.invalid/api/v1/items/b/artwork/backdrop?edge=')));
    expect(pictures(tester), contains(startsWith('http://node.invalid/api/v1/items/a/artwork/poster?edge=')));
    expect(pictures(tester).where((u) => u.contains('/items/c/')), isEmpty, reason: 'c has no pictures to ask for');
    expect(find.byKey(const ValueKey('kind-tile:c')), findsWidgets);

    await tester.tap(find.byKey(const ValueKey('hero-more')));
    await tester.pumpAndSettle();
    expect(opened, ['b']);
  });

  testWidgets('pictures are asked with the session\'s credentials, at a size from the card\'s', (tester) async {
    final api = FakeApi(
      items: [
        fakeItem('a', 'tall', art: const ['poster']),
      ],
    );
    await show(tester, HomeSection(api: api, libraries: const [one], types: Future.value(fakeCatalog)));
    await tester.pumpAndSettle();
    final image = tester
        .widgetList<Image>(find.byType(Image))
        .map((i) => i.image)
        .whereType<NetworkImage>()
        .firstWhere((n) => n.url.contains('/artwork/poster'));
    expect(image.headers, api.headers);
    expect(artEdges, contains(int.parse(Uri.parse(image.url).queryParameters['edge']!)));
  });

  testWidgets('a row shows part of the card after the last whole one', (tester) async {
    final api = FakeApi(items: [for (var i = 0; i < 8; i++) fakeItem('t$i', 'tall')]);
    await show(tester, HomeSection(api: api, libraries: const [one], types: Future.value(fakeCatalog)));
    await tester.pumpAndSettle();
    final row = find.byKey(const ValueKey('row:library:one'));
    final cards = find.descendant(of: row, matching: find.byType(AspectRatio));
    final edges = [for (final e in cards.evaluate()) tester.getRect(find.byWidget(e.widget)).right];
    expect(edges.where((r) => r > 390 && r - 390 < 120), isNotEmpty, reason: 'one card runs past the edge');
  });
}
