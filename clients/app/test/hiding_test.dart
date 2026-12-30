import 'package:areyto_app/api/api.dart';
import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/layout_store.dart';
import 'package:areyto_app/sections/item.dart';
import 'package:areyto_app/sections/library.dart';
import 'package:areyto_app/strings.dart';
import 'package:areyto_app/targets/picture.dart';
import 'package:areyto_app/targets/registry.dart';
import 'package:areyto_app/theme.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/fake_api.dart';

/// A node whose items lists what is out of view only when asked, as the node does: `visibility:any` lists everything.
class HidingApi extends FakeApi {
  HidingApi({super.items, super.views});

  @override
  Future<ItemsPage> items({
    String query = '',
    int offset = 0,
    int limit = 100,
    String sort = '',
    bool counts = false,
    Future<void>? cancel,
  }) async {
    final page = await super.items(
      query: query,
      offset: offset,
      limit: limit,
      sort: sort,
      counts: counts,
      cancel: cancel,
    );
    if (query.contains(showHiddenTerm)) return page;
    final shown = page.items.where((i) => !i.outOfSight).toList();
    return ItemsPage(total: shown.length, items: shown, counts: page.counts, views: page.views);
  }
}

Item hiddenForEveryone(String ref, String kind) => Item(
  ref: ref,
  id: 'lib:src:$ref',
  contentType: 'kit',
  itemKind: kind,
  shape: still(),
  title: ref,
  visibility: 'hidden',
  outOfView: 'hidden',
);

Future<FakeApi> showItem(WidgetTester tester, {bool mayChoose = false, Size size = const Size(390, 844)}) async {
  tester.view.physicalSize = size;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  final item = fakeItem('w', 'broad', title: 'The whole');
  final api = FakeApi(items: [item]);
  api.matchAnswers['w'] = ItemMatches(mayChoose: mayChoose);
  await tester.pumpWidget(
    MaterialApp(
      theme: mediaTheme(),
      home: ItemPage(item: item, api: api, registry: TargetRegistry(const [PictureTarget()]), catalog: fakeCatalog),
    ),
  );
  await tester.pumpAndSettle();
  return api;
}

Future<void> pick(WidgetTester tester, String key) async {
  await tester.tap(find.byKey(const ValueKey('item-menu')));
  await tester.pumpAndSettle();
  await tester.tap(find.byKey(ValueKey(key)));
  await tester.pumpAndSettle();
}

void main() {
  testWidgets('an item\'s page hides it for the person, says so, and Undo shows it again', (tester) async {
    final api = await showItem(tester);
    await tester.tap(find.byKey(const ValueKey('item-menu')));
    await tester.pumpAndSettle();
    expect(find.text(strings.hideForMe), findsOneWidget);
    expect(find.text(strings.hideForEveryone), findsNothing, reason: 'without the right to change metadata');
    await tester.tap(find.byKey(const ValueKey('hide:me:hide')));
    await tester.pumpAndSettle();
    expect(api.written.single.$2.hidden, isTrue);
    expect(find.text(strings.hiddenForMe), findsOneWidget);
    expect(find.byKey(const ValueKey('item-hidden')), findsOneWidget, reason: 'marked hidden on its page');
    await tester.tap(find.byKey(const ValueKey('hide-undo')));
    await tester.pumpAndSettle();
    expect(api.written.last.$2.hidden, isFalse);
    expect(find.byKey(const ValueKey('item-hidden')), findsNothing);
    await tester.tap(find.byKey(const ValueKey('item-menu')));
    await tester.pumpAndSettle();
    expect(find.text(strings.hideForMe), findsOneWidget, reason: 'shown again, it offers to hide');
  });

  testWidgets('hiding an item whose state the page was not given keeps the person\'s place in it', (tester) async {
    final api = await showItem(tester);
    api.states['w'] = const UserState(positionMs: 61000, played: 2, favourite: true, rating: 4);
    await pick(tester, 'hide:me:hide');
    final kept = api.states['w']!;
    expect(kept.hidden, isTrue);
    expect((kept.positionMs, kept.played, kept.favourite, kept.rating), (61000, 2, true, 4));
    await tester.tap(find.byKey(const ValueKey('hide-undo')));
    await tester.pumpAndSettle();
    expect(api.states['w']!.hidden, isFalse);
    expect(api.states['w']!.positionMs, 61000);
  });

  testWidgets('with the right, the page hides the item for everyone; a refusal is said', (tester) async {
    final api = await showItem(tester, mayChoose: true);
    await pick(tester, 'hide:everyone:hide');
    expect(api.visibilities, [('w', 'hidden')]);
    expect(find.text(strings.hiddenForEveryone), findsOneWidget);
    expect(find.byKey(const ValueKey('item-hidden')), findsOneWidget);
    await tester.tap(find.byKey(const ValueKey('hide-undo')));
    await tester.pumpAndSettle();
    expect(api.visibilities.last, ('w', 'shown'));
    api.refuseVisibility = 403;
    await pick(tester, 'hide:everyone:hide');
    expect(find.text(strings.notAllowed), findsOneWidget);
    ScaffoldMessenger.of(tester.element(find.byType(ItemPage))).removeCurrentSnackBar();
    api.refuseVisibility = 500;
    await pick(tester, 'hide:everyone:hide');
    expect(find.text(strings.nodeFailed), findsOneWidget, reason: 'the app\'s words, not the refusal\'s text');
  });

  testWidgets('the page\'s menu is reached and worked by the keyboard', (tester) async {
    final api = await showItem(tester, size: const Size(1280, 800));
    final menu = find.byKey(const ValueKey('item-menu'));
    Focus.of(tester.element(find.descendant(of: menu, matching: find.byType(Icon)).first)).requestFocus();
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pumpAndSettle();
    expect(find.text(strings.hideForMe), findsOneWidget);
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowDown);
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pumpAndSettle();
    expect(api.written.single.$2.hidden, isTrue);
  });

  testWidgets('a library lists hidden entries only with Show hidden, and marks them plainly', (tester) async {
    tester.view.physicalSize = const Size(1280, 900);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final api = HidingApi(
      views: const ['card', 'list'],
      items: [fakeItem('a', 'tall'), hiddenForEveryone('b', 'even'), fakeItem('c', 'broad')],
    );
    api.states['c'] = const UserState(hidden: true);
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: LibrarySection(api: api, layout: MemoryLayoutStore(), section: 'all'),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('card:a')), findsOneWidget);
    expect(find.byKey(const ValueKey('card:b')), findsNothing);
    expect(find.byKey(const ValueKey('card:c')), findsNothing);
    expect(api.pages.last.$1, isNot(contains(showHiddenTerm)));

    await tester.tap(find.byKey(const ValueKey('sort-filter')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('show-hidden')));
    await tester.pumpAndSettle();
    expect(api.pages.last.$1, contains(showHiddenTerm));
    expect(find.byKey(const ValueKey('card:b')), findsOneWidget);
    expect(find.byKey(const ValueKey('card-hidden:b')), findsOneWidget, reason: 'hidden for everyone');
    expect(find.byKey(const ValueKey('card-hidden:c')), findsOneWidget, reason: 'hidden by the person');
    expect(find.byKey(const ValueKey('card-hidden:a')), findsNothing);

    await tester.tap(find.byKey(const ValueKey('view-tab:list')));
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('list-hidden:b')), findsOneWidget);
    expect(find.byKey(const ValueKey('list-hidden:a')), findsNothing);
  });

  testWidgets('on a phone a long press on a card opens its menu; hiding reads the page again', (tester) async {
    tester.view.physicalSize = const Size(390, 844);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final api = HidingApi(views: const ['card']);
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: LibrarySection(api: api, layout: MemoryLayoutStore(), section: 'all'),
        ),
      ),
    );
    await tester.pumpAndSettle();
    await tester.longPress(find.byKey(const ValueKey('card:a')));
    await tester.pumpAndSettle();
    expect(find.text(strings.hideForEveryone), findsOneWidget);
    final before = api.pages.length;
    await tester.tap(find.byKey(const ValueKey('hide:me:hide')));
    await tester.pumpAndSettle();
    expect(api.written.single, ('a', const UserState(hidden: true)).withSame);
    expect(api.pages.length, greaterThan(before), reason: 'the page is read again');
    expect(find.byKey(const ValueKey('card:a')), findsNothing, reason: 'out of view now');
    expect(find.text(strings.hiddenForMe), findsOneWidget);
    await tester.tap(find.byKey(const ValueKey('hide-undo')));
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('card:a')), findsOneWidget);
  });

  testWidgets('a list row\'s menu opens from the keyboard', (tester) async {
    tester.view.physicalSize = const Size(1280, 900);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final api = HidingApi(views: const ['list']);
    await tester.pumpWidget(
      MaterialApp(
        home: Scaffold(
          body: LibrarySection(api: api, layout: MemoryLayoutStore(), section: 'all'),
        ),
      ),
    );
    await tester.pumpAndSettle();
    final row = find.byKey(const ValueKey('list-row:b'));
    Focus.of(tester.element(find.descendant(of: row, matching: find.byType(Row)).first)).requestFocus();
    await tester.pump();
    await tester.sendKeyDownEvent(LogicalKeyboardKey.shift);
    await tester.sendKeyEvent(LogicalKeyboardKey.f10);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.shift);
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('hide:everyone:hide')));
    await tester.pumpAndSettle();
    expect(api.visibilities, [('b', 'hidden')]);
    expect(find.byKey(const ValueKey('list-row:b')), findsNothing);
  });

  test('an item reads its visibility, and is in view without one', () {
    final hidden = Item.of({
      'ref': 'r',
      'id': 'i',
      'visibility': {'word': 'temporary', 'by': 'person:a', 'at': '2026-12-23T00:00:00Z'},
      'out_of_view': 'temporary',
    });
    expect(hidden.visibility, 'temporary');
    expect(hidden.hiddenForEveryone, isTrue);
    final plain = Item.of({'ref': 'r', 'id': 'i'});
    expect(plain.visibility, 'shown');
    expect(plain.outOfSight, isFalse);
    expect(const ApiRefusal(403, 'x').status, 403);
  });
}

extension on (String, UserState) {
  /// The pair, compared by ref and the hidden flag alone.
  Matcher get withSame => predicate<(String, UserState)>((w) => w.$1 == $1 && w.$2.hidden == $2.hidden);
}
