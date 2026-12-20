import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/layout_store.dart';
import 'package:areyto_app/sections/library.dart';
import 'package:areyto_app/strings.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';

import 'support/fake_api.dart';

Widget host(Widget child) => MaterialApp(home: Scaffold(body: child));

double aspectOf(WidgetTester tester, String ref) =>
    tester.widget<AspectRatio>(find.byKey(ValueKey('card-picture:$ref'))).aspectRatio;

void main() {
  fallbackTests();

  testWidgets('the card view lays out each item kind in its card shape', (tester) async {
    final api = FakeApi(views: const ['card', 'list']);
    await tester.pumpWidget(host(LibrarySection(api: api, layout: MemoryLayoutStore(), section: 'all')));
    await tester.pumpAndSettle();

    expect(aspectOf(tester, 'a'), closeTo(2 / 3, 1e-9));
    expect(aspectOf(tester, 'b'), closeTo(1.0, 1e-9));
    expect(aspectOf(tester, 'c'), closeTo(16 / 9, 1e-9));
    expect(find.text('a'), findsOneWidget);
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

    expect(find.text('Layer'), findsOneWidget);
    expect(find.byKey(const ValueKey('facet:layer:net/web')), findsOneWidget);
    await tester.tap(find.byKey(const ValueKey('facet:layer:net/web')));
    await tester.pumpAndSettle();
    expect(api.asked.last, 'items layer:under:net/web');
  });
}

void fallbackTests() {
  testWidgets('a node that does not describe its types still shows its items, as square cards', (tester) async {
    final api = FakeApi(views: const ['card', 'list'], describesTypes: false);
    await tester.pumpWidget(host(LibrarySection(api: api, layout: MemoryLayoutStore(), section: 'all')));
    await tester.pumpAndSettle();
    expect(aspectOf(tester, 'a'), closeTo(1.0, 1e-9));
    expect(find.text('a'), findsOneWidget);
  });
}
