import 'dart:async';

import 'package:areyto_app/api/api.dart';
import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/player/progress.dart';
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
  Future<ItemsPage> items({
    String query = '',
    int offset = 0,
    int limit = 100,
    String sort = '',
    bool counts = false,
    Future<void>? cancel,
  }) async {
    await gate.future;
    return super.items(query: query, offset: offset, limit: limit, sort: sort, counts: counts, cancel: cancel);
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
  rowsTests();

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
      HomeSection(
        api: api,
        libraries: const [one],
        types: Future.value(fakeCatalog),
        onOpen: (i, {among = const []}) => opened.add(i.ref),
      ),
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

const LibraryInfo two = LibraryInfo(id: 'two', name: 'Two', contentTypes: ['kit']);

/// A [FakeApi] whose rows can each be held back or refused, by a word their query holds, and which records whether
/// what it was asked was dropped.
class RowsApi extends FakeApi {
  RowsApi({super.items});

  final Map<String, Completer<void>> held = {};
  final Set<String> refused = {};
  final List<Future<void>> cancels = [];
  final List<String> queries = [];

  @override
  Future<ItemsPage> items({
    String query = '',
    int offset = 0,
    int limit = 100,
    String sort = '',
    bool counts = false,
    Future<void>? cancel,
  }) async {
    queries.add(query);
    if (cancel != null) cancels.add(cancel);
    for (final MapEntry(:key, :value) in held.entries) {
      if (query.contains(key)) await value.future;
    }
    if (refused.any(query.contains)) throw const ApiRefusal(502, 'the node failed');
    return super.items(query: query, offset: offset, limit: limit, sort: sort, counts: counts, cancel: cancel);
  }
}

void rowsTests() {
  final stream = const Shape(temporality: 'recorded', structure: 'stream', stream: StreamShape(durationMs: 60000));

  for (final size in const [Size(390, 844), Size(1400, 900)]) {
    final name = size.width < 600 ? 'on a phone' : 'wide';

    testWidgets('a slow row holds back no other, and keeps its place meanwhile ($name)', (tester) async {
      final api = RowsApi(
        items: [
          fakeItem('a', 'tall', art: const ['poster']),
        ],
      );
      api.held['library:two'] = Completer();
      await show(
        tester,
        HomeSection(api: api, libraries: const [one, two], types: Future.value(fakeCatalog)),
        size: size,
      );
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('row:library:one'), skipOffstage: false), findsOneWidget);
      expect(find.byKey(const ValueKey('hero:a')), findsOneWidget);
      final waiting = find.byKey(const ValueKey('row-skeleton:library:two'), skipOffstage: false);
      expect(waiting, findsOneWidget);
      final before = tester.getSize(waiting).height;
      api.held['library:two']!.complete();
      await tester.pumpAndSettle();
      final row = find.byKey(const ValueKey('row:library:two'), skipOffstage: false);
      expect(row, findsOneWidget);
      expect(tester.getSize(row).height, closeTo(before, 1), reason: 'the place it held is its size');
    });

    testWidgets('a failed row says so and the others show ($name)', (tester) async {
      final api = RowsApi(items: [fakeItem('a', 'tall')]);
      api.refused.add('library:two');
      await show(
        tester,
        HomeSection(api: api, libraries: const [one, two], types: Future.value(fakeCatalog)),
        size: size,
      );
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('row:library:one'), skipOffstage: false), findsOneWidget);
      expect(find.byKey(const ValueKey('row-failed:library:two'), skipOffstage: false), findsOneWidget);
      expect(find.text(strings.rowFailed('Two'), skipOffstage: false), findsOneWidget);
      api.refused.clear();
      final retry = find.ancestor(
        of: find.text(strings.retry, skipOffstage: false),
        matching: find.byType(TextButton, skipOffstage: false),
      );
      tester.widget<TextButton>(retry).onPressed!();
      await tester.pumpAndSettle();
      expect(find.byKey(const ValueKey('row:library:two'), skipOffstage: false), findsOneWidget);
    });
  }

  testWidgets('a later reading that fails is said over what was shown, and tried again', (tester) async {
    final api = RowsApi(items: [fakeItem('a', 'tall')]);
    Widget home(bool shown) => TickerMode(
      enabled: shown,
      child: HomeSection(api: api, libraries: const [one], types: Future.value(fakeCatalog)),
    );
    await show(tester, home(true));
    await tester.pumpAndSettle();
    expect(find.textContaining(strings.notReadAgain), findsNothing);

    api.refused.add('library:one');
    await show(tester, home(false));
    await show(tester, home(true));
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('row:library:one'), skipOffstage: false), findsOneWidget, reason: 'kept');
    expect(find.text('${strings.notReadAgain} ${strings.nodeFailed}'), findsOneWidget);

    api.refused.clear();
    await tester.tap(find.byKey(const ValueKey('try-again')));
    await tester.pumpAndSettle();
    expect(find.textContaining(strings.notReadAgain), findsNothing);
  });

  testWidgets('a place written after the home has read its rows is shown; one behind a page waits', (tester) async {
    final far = fakeItem('far', 'broad', shape: stream);
    final api = RowsApi(items: [far]);
    Widget home(bool shown) => TickerMode(
      enabled: shown,
      child: HomeSection(api: api, libraries: const [one], types: Future.value(fakeCatalog)),
    );
    await show(tester, home(true));
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('row:continue'), skipOffstage: false), findsNothing);

    final keeper = ProgressKeeper(api: api, item: far);
    keeper.position(const Duration(seconds: 20), playing: false);
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('row:continue'), skipOffstage: false), findsOneWidget);

    await show(tester, home(false));
    await tester.pumpAndSettle();
    api.queries.clear();
    keeper.position(const Duration(seconds: 30), playing: false);
    await tester.pumpAndSettle();
    expect(api.queries, isEmpty, reason: 'a home behind a page reads when it is shown again');
    unawaited(keeper.close());
  });

  testWidgets('what is gone on with is asked of the node, latest first, however far down it is', (tester) async {
    final api = RowsApi(
      items: [
        for (var i = 0; i < 150; i++) fakeItem('t$i', 'tall'),
        fakeItem('far', 'broad', shape: stream, art: const ['backdrop']),
        fakeItem('later', 'broad', shape: stream),
      ],
    );
    api.states['far'] = const UserState(positionMs: 1000, lastPlayed: '2026-12-20');
    api.states['later'] = const UserState(positionMs: 2000, lastPlayed: '2026-12-01');
    await show(tester, HomeSection(api: api, libraries: const [one], types: Future.value(fakeCatalog)));
    await tester.pumpAndSettle();
    expect(api.asked, contains('items state:going sort:played'));
    expect(api.asked.where((a) => a == 'items '), isEmpty, reason: 'no page of everything');
    final row = find.byKey(const ValueKey('row:continue'), skipOffstage: false);
    expect(row, findsOneWidget);
    final cards = find.descendant(of: row, matching: find.byType(AspectRatio));
    expect(cards, findsNWidgets(2));
    expect(find.byKey(const ValueKey('hero:far')), findsOneWidget);
  });

  testWidgets('the hero plays from where the person is now, and gives its place when finished', (tester) async {
    final api = RowsApi(
      items: [
        for (var i = 0; i < 30; i++) fakeItem('t$i', 'tall'),
        fakeItem('far', 'broad', shape: stream, art: const ['backdrop']),
        fakeItem('later', 'broad', shape: stream, art: const ['backdrop']),
      ],
    );
    api.states['far'] = const UserState(positionMs: 1000, lastPlayed: '2026-12-20');
    api.states['later'] = const UserState(positionMs: 2000, lastPlayed: '2026-12-01');
    final from = <int?>[];
    await show(
      tester,
      HomeSection(
        api: api,
        libraries: const [one],
        types: Future.value(fakeCatalog),
        perRow: 10,
        onPlay: (item) {
          from.add(item.state?.positionMs);
          api.states['far'] = from.length == 1
              ? const UserState(positionMs: 30000, lastPlayed: '2026-12-21')
              : const UserState(played: 1, lastPlayed: '2026-12-22');
        },
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('hero-play')));
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('hero:far')), findsOneWidget);
    await tester.tap(find.byKey(const ValueKey('hero-play')));
    await tester.pumpAndSettle();
    expect(from, [1000, 30000]);
    expect(find.byKey(const ValueKey('hero:later')), findsOneWidget);
  });

  testWidgets('coming back shows what was there at once, where it was, then reads it again', (tester) async {
    final api = RowsApi(items: [for (var i = 0; i < 12; i++) fakeItem('t$i', 'tall')]);
    const libraries = [one, two, LibraryInfo(id: 'three', name: 'Three'), LibraryInfo(id: 'four', name: 'Four')];
    await show(tester, HomeSection(api: api, libraries: libraries, types: Future.value(fakeCatalog)));
    await tester.pumpAndSettle();
    await tester.drag(find.byKey(const ValueKey('home')), const Offset(0, -500));
    await tester.pumpAndSettle();
    final scrolled = tester.state<ScrollableState>(find.byType(Scrollable).first).position.pixels;
    expect(scrolled, greaterThan(0));

    await tester.pumpWidget(const SizedBox());
    for (final l in libraries) {
      api.held['library:${l.id}'] = Completer();
    }
    api.queries.clear();
    await show(tester, HomeSection(api: api, libraries: libraries, types: Future.value(fakeCatalog)));
    await tester.pump();
    expect(find.byKey(const ValueKey('row:library:one'), skipOffstage: false), findsOneWidget, reason: 'shown at once');
    expect(find.byKey(const ValueKey('row-skeleton:library:one'), skipOffstage: false), findsNothing);
    expect(tester.state<ScrollableState>(find.byType(Scrollable).first).position.pixels, scrolled);
    expect(api.queries.where((q) => q.contains('library:one')), isNotEmpty, reason: 'read again');
    for (final gate in api.held.values) {
      gate.complete();
    }
    await tester.pumpAndSettle();
  });

  testWidgets('the home shown again in the shell reads its rows again, keeping them meanwhile', (tester) async {
    final api = RowsApi();
    Widget home(bool shown) => TickerMode(
      enabled: shown,
      child: HomeSection(api: api, libraries: const [one], types: Future.value(fakeCatalog)),
    );
    await show(tester, home(true));
    await tester.pumpAndSettle();
    await show(tester, home(false));
    await tester.pumpAndSettle();
    api.queries.clear();
    await show(tester, home(true));
    await tester.pump();
    expect(api.queries.where((q) => q.contains('library:one')), isNotEmpty, reason: 'read again');
    expect(find.byKey(const ValueKey('row:library:one'), skipOffstage: false), findsOneWidget);
    await tester.pumpAndSettle();
  });

  testWidgets('what the home still waits for when it goes is dropped', (tester) async {
    final api = RowsApi();
    api.held['library:one'] = Completer();
    await show(tester, HomeSection(api: api, libraries: const [one], types: Future.value(fakeCatalog)));
    await tester.pump();
    expect(api.cancels, isNotEmpty);
    var dropped = 0;
    for (final c in api.cancels) {
      unawaited(c.then((_) => dropped++));
    }
    await tester.pumpWidget(const SizedBox());
    await tester.pump();
    expect(dropped, api.cancels.length);
    api.held['library:one']!.complete();
    await tester.pump();
  });
}
