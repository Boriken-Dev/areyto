import 'dart:async';

import 'package:areyto_app/api/api.dart';
import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/layout_store.dart';
import 'package:areyto_app/player/progress.dart';
import 'package:areyto_app/routes.dart';
import 'package:areyto_app/sections/library.dart';
import 'package:areyto_app/shell/scaffold_shell.dart';
import 'package:areyto_app/views/card.dart';
import 'package:areyto_app/strings.dart';
import 'package:areyto_app/views/facets.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';

import 'support/app.dart';
import 'support/fake_api.dart';

Widget host(Widget child) => MaterialApp(home: Scaffold(body: child));

double aspectOf(WidgetTester tester, String ref) =>
    tester.widget<AspectRatio>(find.byKey(ValueKey('card-picture:$ref'))).aspectRatio;

void main() {
  fallbackTests();
  headerTests();
  laterPagesTests();

  testWidgets('filters leave out what only names items again, and show the commonest values first', (tester) async {
    final many = [for (var i = 0; i < 20; i++) FacetCount(facet: 'maker', value: 'maker $i', count: i + 1)];
    final each = [for (var i = 0; i < 20; i++) FacetCount(facet: 'code', value: 'code $i', count: 1)];
    await tester.pumpWidget(
      host(
        SingleChildScrollView(
          child: FacetFilters(
            counts: [
              const FacetCount(facet: 'title', value: 'One', count: 2),
              const FacetCount(facet: 'sub_label', value: 'x', count: 1),
              ...many,
              ...each,
            ],
            catalog: const Catalog([]),
            onPick: (_) {},
            picked: const {'maker:"maker 0"'},
          ),
        ),
      ),
    );
    expect(find.byKey(const ValueKey('facet:title:One')), findsNothing);
    expect(find.byKey(const ValueKey('facet:code:code 1')), findsNothing, reason: 'a value for each item');
    expect(find.text('Sub label'), findsOneWidget, reason: 'an undescribed facet reads as words');
    expect(find.byKey(const ValueKey('facet:maker:maker 19')), findsOneWidget);
    expect(find.byKey(const ValueKey('facet:maker:maker 5')), findsNothing);
    expect(find.byKey(const ValueKey('facet:maker:maker 0')), findsOneWidget, reason: 'one picked always shows');
    await tester.ensureVisible(find.byKey(const ValueKey('facet-all:maker')));
    await tester.tap(find.byKey(const ValueKey('facet-all:maker')));
    await tester.pump();
    expect(find.byKey(const ValueKey('facet:maker:maker 5')), findsOneWidget);
  });

  testWidgets('a term with a name is shown by it and picked by its value', (tester) async {
    final catalog = Catalog.of({
      'types': [
        {
          'id': 'kit',
          'title': 'Kit',
          'facets': [
            {'id': 'layer', 'title': 'Layer', 'hierarchical': true},
          ],
          'terms': [
            {
              'facet': 'layer',
              'terms': [
                {'id': 'net', 'label': 'Network'},
                {'id': 'net/web', 'label': 'The web', 'parent': 'net'},
              ],
            },
          ],
        },
      ],
    });
    String? picked;
    await tester.pumpWidget(
      host(
        SingleChildScrollView(
          child: FacetFilters(
            counts: const [
              FacetCount(facet: 'layer', value: 'net/web', count: 3),
              FacetCount(facet: 'layer', value: 'net/mail', count: 2),
            ],
            catalog: catalog,
            onPick: (term) => picked = term,
          ),
        ),
      ),
    );
    expect(find.text('Network'), findsOneWidget);
    expect(find.text('mail'), findsOneWidget, reason: 'a term with no name reads as it is');
    await tester.tap(find.text('The web'));
    expect(picked, 'layer:under:net/web');
    expect(catalog.shown(const FacetValue(facet: 'layer', value: 'net/web')), 'The web');
  });

  testWidgets('the card view lays out each item kind in its card shape', (tester) async {
    final api = FakeApi(views: const ['card', 'list']);
    await tester.pumpWidget(host(LibrarySection(api: api, layout: MemoryLayoutStore(), section: 'all')));
    await tester.pumpAndSettle();

    expect(aspectOf(tester, 'a'), closeTo(2 / 3, 1e-9));
    expect(aspectOf(tester, 'b'), closeTo(1.0, 1e-9));
    expect(aspectOf(tester, 'c'), closeTo(16 / 9, 1e-9));
    expect(find.descendant(of: find.byKey(const ValueKey('card:a')), matching: find.text('a')), findsWidgets);
  });

  testWidgets('the list view shows each item kind\'s list columns with their values', (tester) async {
    final api = FakeApi(
      views: const ['list', 'card'],
      values: {
        'a': const [FacetValue(facet: 'year', value: 1999), FacetValue(facet: 'maker', value: 'North')],
        'b': const [FacetValue(facet: 'size', value: '4 MB')],
        'c': const [FacetValue(facet: 'length', value: '01:02:03')],
      },
    );
    await tester.pumpWidget(
      host(LibrarySection(api: api, layout: MemoryLayoutStore({'view:all': 'list'}), section: 'all')),
    );
    await tester.pumpAndSettle();

    for (final title in ['Year', 'Maker', 'Size', 'Length']) {
      expect(find.text(title), findsOneWidget, reason: 'column $title');
    }
    expect(find.text('1999'), findsOneWidget);
    expect(find.text('North'), findsOneWidget);
    expect(find.text('4 MB'), findsOneWidget);
    expect(find.text('01:02:03'), findsOneWidget);
    expect(api.asked.where((a) => a.startsWith('item ')), isEmpty, reason: 'the page carries each row\'s values');
  });

  testWidgets('a card shows the person\'s progress from the state the page lists', (tester) async {
    final api = FakeApi(
      views: const ['card'],
      items: [
        fakeItem(
          'a',
          'broad',
          shape: const Shape(temporality: 'recorded', structure: 'stream', stream: StreamShape(durationMs: 60000)),
        ),
        fakeItem(
          'b',
          'tall',
          shape: const Shape(temporality: 'static', structure: 'sequence', sequence: SequenceShape(count: 10)),
        ),
        fakeItem('c', 'even'),
      ],
    );
    api.states['a'] = const UserState(positionMs: 15000);
    api.states['b'] = const UserState(unit: 4);
    await tester.pumpWidget(host(LibrarySection(api: api, layout: MemoryLayoutStore(), section: 'all')));
    await tester.pumpAndSettle();

    double progressOf(String ref) =>
        tester.widget<LinearProgressIndicator>(find.byKey(ValueKey('card-progress:$ref'))).value!;
    expect(progressOf('a'), closeTo(0.25, 1e-9));
    expect(progressOf('b'), closeTo(0.5, 1e-9), reason: 'the fifth of ten units reached');
    expect(find.byKey(const ValueKey('card-progress:c')), findsNothing, reason: 'no state, no bar');
    expect(api.asked.where((a) => a.startsWith('item ')), isEmpty);
  });

  testWidgets('the node\'s types are asked once a session, whatever the sections', (tester) async {
    final api = FakeApi(views: const ['card', 'list']);
    tester.view.physicalSize = const Size(1200, 800);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(catalogApp(api: api));
    await tester.pumpAndSettle();
    Finder inRail(String text) => find.descendant(of: find.byKey(ShellKeys.rail), matching: find.text(text));
    await tester.tap(inRail('One'));
    await tester.pumpAndSettle();
    await tester.tap(inRail(strings.everything));
    await tester.pumpAndSettle();

    expect(api.asked.where((a) => a == 'types'), hasLength(1));
    expect(aspectOf(tester, 'a'), closeTo(2 / 3, 1e-9), reason: 'cards still take their shapes from the types');
  });

  testWidgets('the chosen view survives a rebuild through the layout store', (tester) async {
    final layout = MemoryLayoutStore();
    final api = FakeApi(views: const ['list', 'card']);
    await tester.pumpWidget(host(LibrarySection(key: const ValueKey(1), api: api, layout: layout, section: 'all')));
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('card-picture:a')), findsOneWidget, reason: 'cards first');

    await tester.tap(find.text(strings.viewList));
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('card-picture:a')), findsNothing);
    expect(layout.read('view:all'), 'list');

    await tester.pumpWidget(host(const SizedBox()));
    await tester.pumpWidget(host(LibrarySection(key: const ValueKey(2), api: api, layout: layout, section: 'all')));
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('card-picture:a')), findsNothing);
    expect(find.byKey(const ValueKey('list-row:a')), findsOneWidget);
  });

  testWidgets('only the views the server says apply are offered', (tester) async {
    final api = FakeApi(views: const ['list', 'card', 'timeline']);
    await tester.pumpWidget(host(LibrarySection(api: api, layout: MemoryLayoutStore(), section: 'all')));
    await tester.pumpAndSettle();
    expect(find.text(strings.viewTimeline), findsOneWidget);
    expect(find.text(strings.viewMap), findsNothing);
    expect(find.text(strings.viewGraph), findsNothing);
  });

  testWidgets('facet filters show the result\'s counts, hierarchical ones as a tree, and narrow the query', (
    tester,
  ) async {
    final api = FakeApi(
      views: const ['card', 'list'],
      counts: const [
        FacetCount(facet: 'year', value: '1999', count: 2),
        FacetCount(facet: 'layer', value: 'net', count: 3),
        FacetCount(facet: 'layer', value: 'net/web', count: 1),
      ],
    );
    await tester.pumpWidget(host(LibrarySection(api: api, layout: MemoryLayoutStore(), section: 'all')));
    await tester.pumpAndSettle();
    expect(find.text('Layer'), findsNothing, reason: 'under the sort and filter button on a window this narrow');
    await tester.tap(find.byKey(const ValueKey('sort-filter')));
    await tester.pumpAndSettle();

    expect(find.text('Layer'), findsOneWidget);
    expect(find.byKey(const ValueKey('facet:layer:net/web')), findsOneWidget);
    await tester.tap(find.byKey(const ValueKey('facet:layer:net/web')));
    await tester.pumpAndSettle();
    expect(api.asked.last, 'items layer:under:net/web');
  });

  testWidgets('with nothing filtered a section browses the top of the catalog; a filter asks without it', (
    tester,
  ) async {
    final api = FakeApi(
      views: const ['card'],
      counts: const [FacetCount(facet: 'year', value: '1999', count: 2)],
    );
    await tester.pumpWidget(
      host(LibrarySection(api: api, layout: MemoryLayoutStore(), section: 'one', query: 'library:one')),
    );
    await tester.pumpAndSettle();
    expect(api.asked.last, 'items library:one $topOfCatalog');
    await tester.tap(find.byKey(const ValueKey('sort-filter')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('facet:year:1999')));
    await tester.pumpAndSettle();
    expect(api.asked.last, 'items library:one year:1999');
  });

  testWidgets('the next page loads as the end comes near, with no button', (tester) async {
    tester.view.physicalSize = const Size(390, 844);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final api = FakeApi(views: const ['card'], items: [for (var i = 0; i < 230; i++) fakeItem('i$i', 'even')]);
    await tester.pumpWidget(host(LibrarySection(api: api, layout: MemoryLayoutStore(), section: 'all')));
    await tester.pump();
    await tester.pump(const Duration(milliseconds: 500));
    expect(find.text(strings.itemsShown(100, 230)), findsOneWidget);
    expect(find.byType(TextButton), findsNothing);
    for (var i = 0; i < 60 && !api.pages.any((p) => p.$2 == 200); i++) {
      await tester.drag(find.byType(Scrollable).first, const Offset(0, -2000));
      await tester.pump();
      await tester.pump(const Duration(milliseconds: 500));
    }
    expect([for (final p in api.pages) p.$2], [0, 100, 200]);
    expect(find.text('230'), findsOneWidget, reason: 'every item loaded');
  });

  testWidgets('a wide window hides the sort and filter panel until its button shows it, and keeps the choice', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(1440, 900);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final api = FakeApi(
      views: const ['card'],
      counts: const [FacetCount(facet: 'year', value: '1999', count: 2)],
    );
    final layout = MemoryLayoutStore();
    Future<void> show() async {
      await tester.pumpWidget(host(LibrarySection(key: UniqueKey(), api: api, layout: layout, section: 'all')));
      await tester.pumpAndSettle();
    }

    await show();
    expect(find.byKey(const ValueKey('facet:year:1999')), findsNothing, reason: 'hidden at first');
    await tester.tap(find.byKey(const ValueKey('sort-filter')));
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('facet:year:1999')), findsOneWidget, reason: 'the panel beside the cards');
    expect(find.byType(BottomSheet), findsNothing);
    await show();
    expect(find.byKey(const ValueKey('facet:year:1999')), findsOneWidget, reason: 'the choice kept');
    await tester.tap(find.byKey(const ValueKey('sort-filter')));
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('facet:year:1999')), findsNothing, reason: 'hidden again by the same button');
    expect(layout.read('filters'), 'hidden');
  });
}

void fallbackTests() {
  testWidgets('a node that does not describe its types still shows its items, as square cards', (tester) async {
    final api = FakeApi(views: const ['card', 'list'], describesTypes: false);
    await tester.pumpWidget(host(LibrarySection(api: api, layout: MemoryLayoutStore(), section: 'all')));
    await tester.pumpAndSettle();
    expect(aspectOf(tester, 'a'), closeTo(1.0, 1e-9));
    expect(find.descendant(of: find.byKey(const ValueKey('card:a')), matching: find.text('a')), findsWidgets);
  });

  testWidgets('types the node could not be asked for are asked again, and the cards take their shapes', (tester) async {
    final api = UnreachedTypes(0);
    await tester.pumpWidget(
      catalogApp(api: api, address: TestPageAddress('/all'), layout: MemoryLayoutStore({'view:all': 'card'})),
    );
    await tester.pumpAndSettle();
    expect(aspectOf(tester, 'a'), closeTo(1.0, 1e-9), reason: 'square until the types come');
    final asked = api.pages.length;

    await tester.pump(const Duration(seconds: 16));
    await tester.pumpAndSettle();
    expect(aspectOf(tester, 'a'), closeTo(2 / 3, 1e-9));
    expect(api.typesAsked, 2);
    expect(api.pages.length, asked, reason: 'the items shown are not read again');
    await tester.pump(const Duration(minutes: 1));
    expect(api.typesAsked, 2, reason: 'they came: asked no more');
  });

  testWidgets('a node with no types to describe is asked once', (tester) async {
    final api = UnreachedTypes(404);
    await tester.pumpWidget(catalogApp(api: api, address: TestPageAddress('/all')));
    await tester.pumpAndSettle();
    await tester.pump(const Duration(minutes: 1));
    expect(api.typesAsked, 1);
  });
}

/// A node whose first answer for its types is a refusal of [status].
class UnreachedTypes extends FakeApi {
  UnreachedTypes(this.status) : super(views: const ['card', 'list']);

  final int status;
  int typesAsked = 0;

  @override
  Future<Catalog> catalog() async {
    if (++typesAsked == 1) throw ApiRefusal(status, 'no types');
    return super.catalog();
  }
}

void headerTests() {
  for (final (name, size) in const [('a phone', Size(360, 780)), ('a medium window', Size(640, 900))]) {
    testWidgets('the section\'s header holds text at twice its size on $name', (tester) async {
      tester.view.physicalSize = size;
      tester.view.devicePixelRatio = 1;
      tester.platformDispatcher.textScaleFactorTestValue = 2;
      addTearDown(tester.view.reset);
      addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
      await tester.pumpWidget(
        host(LibrarySection(api: FakeApi(), layout: MemoryLayoutStore(), section: 'all', title: 'Everything')),
      );
      await tester.pumpAndSettle();
      expect(tester.takeException(), isNull);
      final controls = [
        find.byKey(const ValueKey('sort-filter')),
        find.byKey(const ValueKey('view-menu')),
        for (final v in const ['list', 'card', 'map', 'timeline', 'graph']) find.byKey(ValueKey('view-tab:$v')),
      ];
      for (final control in controls.where((c) => c.evaluate().isNotEmpty)) {
        expect(tester.getRect(control).right, lessThanOrEqualTo(size.width), reason: '$control is on screen');
      }
    });
  }
}

void laterPagesTests() {
  List<String> shown(WidgetTester tester) => [
    for (final i in tester.widget<CardView>(find.byType(CardView)).items) i.ref,
  ];

  Item shownItem(WidgetTester tester, String ref) =>
      tester.widget<CardView>(find.byType(CardView)).items.firstWhere((i) => i.ref == ref);

  /// A section of [count] items on a phone, scrolled until [loaded] of them are, or more (one drag can ask for two
  /// pages here); what it answers comes back to it from behind another page.
  Future<(FakeApi, Future<void> Function())> scrolled(
    WidgetTester tester,
    int count,
    int loaded, {
    ListState list = ListState.none,
    Future<void> Function(FakeApi api, Item item)? opens,
  }) async {
    tester.view.physicalSize = const Size(390, 844);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final api = FakeApi(views: const ['card'], items: [for (var i = 0; i < count; i++) fakeItem('i$i', 'even')]);
    Widget section(bool front) => host(
      TickerMode(
        enabled: front,
        child: LibrarySection(
          api: api,
          layout: MemoryLayoutStore(),
          section: 'all',
          list: list,
          onOpen: opens == null ? null : (item, {List<Item>? among}) => opens(api, item),
        ),
      ),
    );
    await tester.pumpWidget(section(true));
    await tester.pumpAndSettle();
    for (var i = 0; i < 80 && shown(tester).length < loaded; i++) {
      await tester.drag(find.byType(CardView), const Offset(0, -900));
      await tester.pumpAndSettle();
    }
    expect(shown(tester).length, greaterThanOrEqualTo(loaded));
    return (
      api,
      () async {
        await tester.pumpWidget(section(false));
        await tester.pumpWidget(section(true));
        await tester.pump();
      },
    );
  }

  Future<void> toTheEnd(WidgetTester tester) async {
    for (var i = 0; i < 40; i++) {
      await tester.drag(find.byType(CardView), const Offset(0, -900));
      await tester.pump(const Duration(milliseconds: 100));
    }
  }

  void expectAsTheNode(WidgetTester tester, FakeApi api) {
    final refs = shown(tester);
    expect(refs.toSet(), hasLength(refs.length), reason: 'none twice');
    expect(refs, [for (final i in api.itemList.take(refs.length)) i.ref], reason: 'none missed');
  }

  testWidgets('a return reads only the first page when it and the total are as shown', (tester) async {
    final (api, comeBack) = await scrolled(tester, 250, 250);
    api.pages.clear();
    await comeBack();
    await tester.pumpAndSettle();
    expect([for (final p in api.pages) p.$2], [0]);
    expect(shown(tester), [for (var i = 0; i < 250; i++) 'i$i']);

    // A place a player left is shown on an item of a later page, which was not read again.
    final keeper = ProgressKeeper(api: api, item: shownItem(tester, 'i220'));
    keeper.position(const Duration(seconds: 20), playing: false);
    await tester.pumpAndSettle();
    expect(shownItem(tester, 'i220').state?.positionMs, 20000);
    await comeBack();
    await tester.pumpAndSettle();
    expect(shownItem(tester, 'i220').state?.positionMs, 20000);
    unawaited(keeper.close());
  });

  testWidgets('an item of a later page changed on its own page shows it on return, read again alone', (tester) async {
    final (api, _) = await scrolled(
      tester,
      250,
      250,
      opens: (api, item) async => api.states[item.ref] = const UserState(favourite: true),
    );
    await toTheEnd(tester);
    api.pages.clear();
    await tester.tap(find.byKey(const ValueKey('card:i249')));
    await tester.pumpAndSettle();
    expect([for (final p in api.pages) p.$2], [0, 249]);
    expect(shownItem(tester, 'i249').state?.favourite, isTrue);
    expect(shown(tester), hasLength(250));
  });

  testWidgets('a place kept while the pages are read again is not lost with the old ones', (tester) async {
    final (api, comeBack) = await scrolled(tester, 250, 250);
    final held = Completer<void>();
    // The last page is read before the place is kept, and the answer to the one before it comes after.
    api.answerAfter = (call) => call.endsWith('@200') ? held.future : null;
    api.itemList.removeAt(3);
    await comeBack();
    final keeper = ProgressKeeper(api: api, item: shownItem(tester, 'i50'));
    keeper.position(const Duration(seconds: 20), playing: false);
    await tester.pump(const Duration(seconds: 3));
    held.complete();
    await tester.pumpAndSettle();
    expect(shownItem(tester, 'i50').state?.positionMs, 20000);
    unawaited(keeper.close());
  });

  testWidgets('an item of a later page hidden from its menu is marked, with hidden items listed', (tester) async {
    final (api, _) = await scrolled(tester, 250, 250, list: const ListState(hidden: true));
    await toTheEnd(tester);
    api.pages.clear();
    await tester.longPress(find.byKey(const ValueKey('card:i249')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('hide:me:hide')));
    await tester.pumpAndSettle();
    // Neither the first page nor the total moved: the later pages are read again for the item's sake.
    expect([for (final p in api.pages) p.$2], [0, 100, 200]);
    expect(shownItem(tester, 'i249').hiddenForMe, isTrue);
  });

  for (final (name, change) in <(String, void Function(List<Item>))>[
    ('one more at the top', (items) => items.insert(0, fakeItem('new', 'even'))),
    ('one left the first page', (items) => items.removeAt(3)),
  ]) {
    testWidgets('a return reads the later pages again, with $name', (tester) async {
      final (api, comeBack) = await scrolled(tester, 250, 250);
      api.pages.clear();
      change(api.itemList);
      await comeBack();
      await tester.pumpAndSettle();
      expect([for (final p in api.pages) p.$2], [0, 100, 200]);
      expect(shown(tester).length, greaterThanOrEqualTo(249), reason: 'what was loaded stays loaded');
      expectAsTheNode(tester, api);
    });
  }

  testWidgets('a person scrolling while the pages are read again gets the next page', (tester) async {
    final (api, comeBack) = await scrolled(tester, 550, 200);
    final had = shown(tester).length;
    final held = Completer<void>();
    var holding = true;
    // Only the reading again is held: the first ask for the second page.
    api.answerAfter = (call) {
      if (!holding || !call.endsWith('@100')) return null;
      holding = false;
      return held.future;
    };
    api.itemList.removeAt(3);
    await comeBack();
    await toTheEnd(tester);
    expect(shown(tester).length, greaterThan(had), reason: 'the next page is not held up');
    final now = shown(tester).length;
    held.complete();
    await tester.pumpAndSettle();
    expect(shown(tester).length, greaterThanOrEqualTo(now), reason: 'what came meanwhile stays loaded');
    expectAsTheNode(tester, api);
  });

  testWidgets('a next page still on its way when the pages are read again is asked again', (tester) async {
    final (api, comeBack) = await scrolled(tester, 550, 200);
    final had = shown(tester).length;
    final again = Completer<void>();
    final next = Completer<void>();
    api.answerAfter = (call) => call.endsWith('@100')
        ? again.future
        : call.endsWith('@$had')
        ? next.future
        : null;
    api.itemList.removeAt(3);
    await comeBack();
    await toTheEnd(tester);
    api.pages.clear();
    again.complete();
    await tester.pump();
    await tester.pump();
    expect([for (final p in api.pages) p.$2], contains(had), reason: 'asked again, with no more scrolling');
    next.complete();
    await tester.pumpAndSettle();
    expect(shown(tester).length, greaterThan(had));
    expectAsTheNode(tester, api);
  });
}
