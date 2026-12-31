import 'dart:async';

import 'package:areyto_app/api/api.dart';
import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/player/player_page.dart';
import 'package:areyto_app/player/progress.dart';
import 'package:areyto_app/sections/item.dart';
import 'package:areyto_app/strings.dart';
import 'package:areyto_app/targets/picture.dart';
import 'package:areyto_app/targets/registry.dart';
import 'package:areyto_app/targets/system.dart';
import 'package:areyto_app/theme.dart';
import 'package:areyto_app/views/artwork.dart';
import 'package:caney_player/caney_player.dart';
import 'package:caney_player/testing.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/fake_api.dart';
import 'support/player.dart';

/// The targets of a platform that plays any stream.
final TargetRegistry playing = TargetRegistry([SystemTarget(), const PictureTarget()]);

const Shape stream = Shape(temporality: 'recorded', structure: 'stream', stream: StreamShape(durationMs: 6000000));

const List<Chapter> chapters = [
  Chapter(
    title: 'Opening',
    selector: Selector(kind: 'time', value: '0-600000'),
  ),
  Chapter(
    title: 'Middle',
    selector: Selector(kind: 'time', value: '600000-3000000'),
  ),
  Chapter(
    title: 'End',
    selector: Selector(kind: 'time', value: '3000000-'),
  ),
];

Future<FakeApi> showPage(
  WidgetTester tester, {
  Size size = const Size(390, 844),
  Item? item,
  void Function(FakeApi api)? node,
}) async {
  tester.view.physicalSize = size;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  final whole =
      item ??
      fakeItem(
        'w',
        'broad',
        title: 'The whole',
        shape: stream,
        format: 'video/x-film',
        art: const ['backdrop', 'poster'],
      );
  final api = FakeApi(
    items: [whole],
    values: {
      'w': const [
        FacetValue(facet: 'year', value: 2001),
        FacetValue(facet: 'summary', value: 'What it is about.', source: 'nfo'),
        FacetValue(facet: 'maker', value: 'North', source: 'nfo'),
      ],
    },
  );
  api.chapterLists['w'] = chapters;
  api.partLists['w'] = [fakeItem('p1', 'broad', title: 'First part'), fakeItem('p2', 'broad', title: 'Second part')];
  node?.call(api);
  await tester.pumpWidget(
    MaterialApp(
      theme: mediaTheme(),
      home: ItemPage(item: whole, api: api, registry: playing, catalog: fakeCatalog),
    ),
  );
  await tester.pumpAndSettle();
  return api;
}

void main() {
  setUp(standInPlayers);

  testWidgets('a page whose detail cannot be read says why, and Try again reads it', (tester) async {
    var down = true;
    await showPage(
      tester,
      item: fakeItem('w', 'broad', title: 'The whole'),
      node: (api) => api.refuse = (call) => down && call == 'item w' ? const ApiRefusal(0, 'SocketException') : null,
    );
    expect(find.text('${strings.didNotLoad} ${strings.nodeUnreachable}'), findsOneWidget);
    expect(find.byKey(const ValueKey('item-cannot-play')), findsNothing);

    down = false;
    await tester.tap(find.byKey(const ValueKey('try-again')));
    await tester.pumpAndSettle();
    expect(find.textContaining(strings.didNotLoad), findsNothing);
  });

  test('a time chapter opens the player at its start, a units chapter at its first unit', () {
    final item = fakeItem('w', 'broad', shape: stream, format: 'video/x-film');
    expect(atChapter(item, chapters[1]).state!.positionMs, 600000);
    final pages = atChapter(
      item,
      const Chapter(
        title: 'Two',
        selector: Selector(kind: 'units', value: '12-30'),
      ),
    );
    expect(pages.state!.unit, 12);
    expect(chapters[2].selector.end, isNull);
    expect(chapters[1].selector.end, const Duration(minutes: 50));
  });

  test('the facts are the year, the length, then the kind\'s own', () {
    final item = fakeItem('w', 'broad', shape: stream, format: 'video/x-film');
    expect(
      factsOf(
        item,
        const [FacetValue(facet: 'year', value: 2001), FacetValue(facet: 'maker', value: 'north')],
        const Catalog([
          ContentTypeInfo(
            id: 'kit',
            title: 'Kit',
            itemKinds: [
              ItemKindInfo(id: 'broad', title: 'Broad', detail: ['maker']),
            ],
            terms: [
              FacetTerms(facet: 'maker', labels: {'north': 'The North'}),
            ],
          ),
        ]),
      ),
      ['2001', '1 h 40 min', 'The North'],
    );
  });

  testWidgets('the page shows the backdrop, title, facts, overview, chapters, parts and facets', (tester) async {
    await showPage(tester);
    expect(find.text('The whole'), findsOneWidget);
    expect(
      find.descendant(
        of: find.byKey(const ValueKey('item-backdrop')),
        matching: find.byKey(const ValueKey('art:w:backdrop')),
      ),
      findsOneWidget,
    );
    expect(find.text('2001  ·  1 h 40 min'), findsOneWidget);
    expect(find.byKey(const ValueKey('item-overview')), findsOneWidget);
    expect(find.byKey(const ValueKey('item-play')), findsOneWidget);
    expect(find.byKey(const ValueKey('chapter:0')), findsOneWidget);
    expect(find.text('Opening'), findsOneWidget);
    await tester.scrollUntilVisible(find.text('Second part'), 200, scrollable: find.byType(Scrollable).first);
    expect(find.text('First part'), findsOneWidget);
    await tester.scrollUntilVisible(find.text('North'), 200, scrollable: find.byType(Scrollable).first);
    expect(find.textContaining('nfo'), findsNothing, reason: 'a provider is no concern of a reader');
  });

  testWidgets('a chapter the node makes a picture of asks for it, and shows its number until it comes', (tester) async {
    await showPage(
      tester,
      node: (api) => api.chapterLists['w'] = [
        for (final (i, c) in chapters.indexed) Chapter(title: c.title, selector: c.selector, art: i),
      ],
    );
    final first = find.descendant(of: find.byKey(const ValueKey('chapter:0')), matching: find.byType(ChapterArt));
    expect(tester.widget<ChapterArt>(first).place, 0);
    expect(
      find.descendant(of: first, matching: find.text('1')),
      findsOneWidget,
      reason: 'no picture comes in a test',
    );
  });

  test('pictures are asked for one after another, and one that fails or hangs holds up none', () async {
    final told = <String>[];
    final turns = OneByOne(atMost: const Duration(milliseconds: 20));
    Future<void> of(String name, Future<void> Function() work) => turns.run(() {
      told.add(name);
      return work();
    });
    final first = Completer<void>();
    unawaited(of('first', () => first.future));
    unawaited(of('fails', () async => throw StateError('no')));
    unawaited(of('hangs', () => Completer<void>().future));
    final last = of('last', () async {});
    await Future<void>.delayed(Duration.zero);
    expect(told, ['first']);
    first.complete();
    await last;
    expect(told, ['first', 'fails', 'hangs', 'last']);
  });

  testWidgets('a page whose item came with no state reads it, and offers Resume', (tester) async {
    await showPage(tester, node: (api) => api.states['w'] = const UserState(positionMs: 600000));
    expect(find.widgetWithText(FilledButton, strings.resume), findsOneWidget);
  });

  testWidgets('a page whose item came with its state does not ask for it', (tester) async {
    final item = fakeItem(
      'w',
      'broad',
      shape: stream,
      format: 'video/x-film',
      state: const UserState(positionMs: 600000),
    );
    final api = await showPage(tester, item: item);
    expect(api.asked, isNot(contains('read-state w')));
    expect(find.widgetWithText(FilledButton, strings.resume), findsOneWidget);
  });

  testWidgets('what a player wrote while the state was read is newer, and stays', (tester) async {
    final read = Completer<void>();
    final api = await showPage(
      tester,
      node: (api) => api
        ..states['w'] = const UserState(positionMs: 600000)
        ..answerAfter = (call) => call == 'state w' ? read.future : null,
    );
    final item = fakeItem('w', 'broad', shape: stream, format: 'video/x-film');
    final keeper = ProgressKeeper(api: api, item: item);
    api.answerAfter = null;
    keeper.finished();
    await tester.pumpAndSettle();
    read.complete();
    await tester.pumpAndSettle();
    expect(find.widgetWithText(FilledButton, strings.play), findsOneWidget);
    expect(find.widgetWithText(FilledButton, strings.resume), findsNothing);
    await keeper.close();
  });

  testWidgets('a run of chapters made an entry: first and last picked, named, posted, listed', (tester) async {
    final api = await showPage(tester, size: const Size(800, 1280));
    await tester.tap(find.byKey(const ValueKey('item-make-entry')));
    await tester.pumpAndSettle();
    final create = find.byKey(const ValueKey('entry-create'));
    expect(tester.widget<FilledButton>(create).onPressed, isNull, reason: 'no name yet');
    await tester.enterText(find.byKey(const ValueKey('entry-name')), 'Best bit');
    await tester.tap(find.byKey(const ValueKey('entry-first')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('2. Middle').last);
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('entry-last:1')));
    await tester.pumpAndSettle();
    await tester.tap(find.text('3. End').last);
    await tester.pumpAndSettle();
    await tester.tap(create);
    await tester.pumpAndSettle();

    expect(api.asked, contains('make-part w Best bit 1 2'));
    expect(find.text(strings.entryMade('Best bit')), findsOneWidget);
    expect(api.asked.where((a) => a == 'parts w'), hasLength(2), reason: 'the parts are read again');
  });

  testWidgets('making an entry without the right says so', (tester) async {
    final api = await showPage(tester);
    api.refuseParts = 403;
    await tester.tap(find.byKey(const ValueKey('item-make-entry')));
    await tester.pumpAndSettle();
    await tester.enterText(find.byKey(const ValueKey('entry-name')), 'Mine');
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey('entry-create')));
    await tester.pumpAndSettle();
    expect(find.text(strings.notAllowed), findsOneWidget);
  });

  testWidgets('an item with no chapters offers no entry and no strip', (tester) async {
    final api = FakeApi(items: [fakeItem('x', 'tall')]);
    await tester.pumpWidget(
      MaterialApp(
        home: ItemPage(item: api.itemList.single, api: api, registry: TargetRegistry.standard(), catalog: fakeCatalog),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('item-make-entry')), findsNothing);
    expect(find.byKey(const ValueKey('chapter:0')), findsNothing);
    expect(find.byKey(const ValueKey('kind-tile:x')), findsWidgets, reason: 'no pictures: the tinted face');
  });

  testWidgets('an item nothing here plays says what it is and why in one line, with no Play', (tester) async {
    addTearDown(standIn(use: (_) => const PackagingUse(reads: false)));
    final api = FakeApi(
      items: [fakeItem('x', 'broad', title: 'Odd', shape: stream, format: 'video/x-odd')],
    );
    api.partLists['x'] = [fakeItem('x1', 'broad', title: 'Its part')];
    await tester.pumpWidget(
      MaterialApp(
        home: ItemPage(item: api.itemList.single, api: api, registry: TargetRegistry.standard(), catalog: fakeCatalog),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('item-play')), findsNothing);
    expect(find.text(strings.cannotPlay('Broad · video/x-odd', strings.noPlayer('video/x-odd'))), findsOneWidget);
    expect(find.byKey(const ValueKey('part:x1')), findsOneWidget);
    expect(
      find.descendant(of: find.byKey(const ValueKey('part:x1')), matching: find.byIcon(Icons.play_circle_outline)),
      findsNothing,
    );
  });

  testWidgets('a container shows its members as cards, and Play plays the first not finished', (tester) async {
    tester.view.physicalSize = const Size(390, 844);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    const box = Shape(temporality: 'static', structure: 'container');
    final members = [
      fakeItem(
        'm1',
        'broad',
        title: 'One',
        shape: stream,
        format: 'video/x-film',
      ).listed(state: const UserState(played: 1)),
      fakeItem('m2', 'broad', title: 'Two', shape: stream, format: 'video/x-film'),
      fakeItem('m3', 'broad', title: 'Three', shape: stream, format: 'video/x-film'),
    ];
    final api = FakeApi(
      items: [fakeItem('c', 'even', title: 'The set', shape: box)],
    );
    api.partLists['c'] = members;
    await tester.pumpWidget(
      MaterialApp(
        home: ItemPage(item: api.itemList.single, api: api, registry: playing, catalog: fakeCatalog),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('card:m1')), findsOneWidget);
    expect(find.byKey(const ValueKey('card-play:m2')), findsOneWidget, reason: 'a member plays from its card');
    expect(firstToPlay(members)?.ref, 'm2');
    await tester.tap(find.byKey(const ValueKey('item-play')));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 400));
    expect(find.byType(PlayerPage), findsOneWidget);
    expect(tester.widget<PlayerPage>(find.byType(PlayerPage)).item.ref, 'm2');
  });

  testWidgets('a container of stills opens straight to their grid', (tester) async {
    const box = Shape(temporality: 'static', structure: 'container');
    final api = FakeApi(
      items: [fakeItem('s', 'even', title: 'A stack', shape: box)],
    );
    api.partLists['s'] = [fakeItem('s1', 'even', format: 'image/png'), fakeItem('s2', 'even', format: 'image/jpeg')];
    final opened = <(String, int)>[];
    await tester.pumpWidget(
      MaterialApp(
        home: ItemPage(
          item: api.itemList.single,
          api: api,
          registry: playing,
          catalog: fakeCatalog,
          onOpen: (i, {among = const []}) => opened.add((i.ref, among.length)),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('still-grid')), findsOneWidget);
    expect(find.byKey(const ValueKey('item-play')), findsNothing);
    await tester.tap(find.byKey(const ValueKey('card:s2')));
    await tester.pumpAndSettle();
    expect(opened, [('s2', 2)], reason: 'opened among the stack');
  });
}
