import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/app.dart';
import 'package:areyto_app/layout_store.dart';
import 'package:areyto_app/sections/library.dart';
import 'package:areyto_app/shell/scaffold_shell.dart';
import 'package:areyto_app/strings.dart';
import 'package:areyto_app/targets/registry.dart';
import 'package:areyto_app/views/facets.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';

import 'support/fake_api.dart';

Widget host(Widget child) => MaterialApp(home: Scaffold(body: child));

double aspectOf(WidgetTester tester, String ref) =>
    tester.widget<AspectRatio>(find.byKey(ValueKey('card-picture:$ref'))).aspectRatio;

void main() {
  fallbackTests();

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
    await tester.pumpWidget(
      MaterialApp(
        home: CatalogHome(api: api, layout: MemoryLayoutStore(), registry: TargetRegistry.standard()),
      ),
    );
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
}
