import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/player/reader.dart';
import 'package:areyto_app/strings.dart';
import 'package:areyto_app/targets/records.dart';
import 'package:areyto_app/targets/registry.dart';
import 'package:areyto_app/views/icon.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';

import 'support/fake_api.dart';

Widget host(Widget child) => MaterialApp(
  home: Scaffold(body: SizedBox(width: 800, height: 600, child: child)),
);

class LabelledPages implements PageSource {
  @override
  Widget page(BuildContext context, int index) => ColoredBox(color: Colors.white, child: Text('p$index'));
}

class FakeRows extends RowSource {
  FakeRows(this._count);

  int _count;

  @override
  List<String> get columns => const ['No.', 'From', 'Length'];

  @override
  int get count => _count;

  @override
  Future<List<List<Object?>>> rows(int offset, int count) async => [
    for (var i = offset; i < offset + count && i < _count; i++) ['row $i', 'h$i', i * 10],
  ];

  void grow(int by) {
    _count += by;
    notifyListeners();
  }
}

void main() {
  test('spreads: pairs after the cover, a double page alone', () {
    const shape = SequenceShape(
      count: 6,
      direction: 'rtl',
      spreads: 'pairs_after_cover',
      units: [UnitFlags(index: 3, double: true)],
    );
    expect(spreadsOf(shape), [
      [0],
      [1, 2],
      [3],
      [4, 5],
    ]);
  });

  testWidgets('a right-to-left reader shows the next page on the left, and a double page alone across the spread', (
    tester,
  ) async {
    const shape = SequenceShape(
      count: 6,
      direction: 'rtl',
      spreads: 'pairs_after_cover',
      units: [UnitFlags(index: 3, double: true)],
    );
    await tester.pumpWidget(host(PageReader(shape: shape, pages: LabelledPages(), initial: 1)));
    await tester.pumpAndSettle();

    final one = tester.getRect(find.byKey(const ValueKey('page:1')));
    final two = tester.getRect(find.byKey(const ValueKey('page:2')));
    expect(two.left, lessThan(one.left), reason: 'the next page is on the left');

    final nextButton = tester.getCenter(find.byTooltip(strings.next));
    expect(nextButton.dx, lessThan(400), reason: 'next is on the left when reading right to left');
    await tester.tap(find.byTooltip(strings.next));
    await tester.pumpAndSettle();

    expect(find.byKey(const ValueKey('page:3')), findsOneWidget);
    expect(find.byKey(const ValueKey('page:4')), findsNothing);
    final spread = tester.getRect(find.byKey(const ValueKey('spread')));
    final double = tester.getRect(find.byKey(const ValueKey('page:3')));
    expect(double.width, closeTo(spread.width, 1));
  });

  testWidgets('the records target shows rows from its source and follows the clock when live', (tester) async {
    final rows = FakeRows(3);
    await tester.pumpWidget(host(RecordsView(source: rows, live: true)));
    await tester.pumpAndSettle();
    expect(find.text('From'), findsOneWidget);
    expect(find.text('row 0'), findsOneWidget);
    expect(find.text('h2'), findsOneWidget);

    rows.grow(200);
    await tester.pumpAndSettle();
    expect(find.text('row 202'), findsOneWidget, reason: 'the newest row is in view');
    expect(find.text('row 0'), findsNothing);
  });

  testWidgets('a recorded source is not followed', (tester) async {
    final rows = FakeRows(3);
    await tester.pumpWidget(host(RecordsView(source: rows, live: false)));
    await tester.pumpAndSettle();
    rows.grow(200);
    await tester.pumpAndSettle();
    expect(find.text('row 0'), findsOneWidget);
  });

  testWidgets('the records target is picked for an item whose rows the app can read', (tester) async {
    final registry = TargetRegistry.standard(rowSources: [(item) => item.format == 'x/rows' ? FakeRows(2) : null]);
    final rowsItem = fakeItem(
      'r',
      'even',
      format: 'x/rows',
      shape: const Shape(temporality: 'live', structure: 'stream'),
    );
    await tester.pumpWidget(
      host(
        ItemPlayer(
          item: rowsItem,
          registry: registry,
          api: FakeApi(items: [rowsItem]),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('row 1'), findsOneWidget);
    expect(find.text(strings.live), findsOneWidget, reason: 'live chrome');
  });

  testWidgets('an unknown symbol draws the generic icon', (tester) async {
    await tester.pumpWidget(host(const ItemIcon(icon: IconRef(symbol: 'nope'))));
    expect(find.byKey(genericIconKey), findsOneWidget);
    await tester.pumpWidget(host(const ItemIcon(icon: IconRef())));
    expect(find.byKey(genericIconKey), findsOneWidget);
    await tester.pumpWidget(host(const ItemIcon(icon: IconRef(symbol: 'book'))));
    expect(find.byKey(genericIconKey), findsNothing);
  });

  testWidgets('an item no target fits says there is no way to play it here', (tester) async {
    final odd = fakeItem('z', 'even', format: 'x/unknown');
    await tester.pumpWidget(
      host(
        ItemPlayer(
          item: odd,
          registry: TargetRegistry.standard(),
          api: FakeApi(items: [odd]),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text(strings.noTarget), findsOneWidget);
  });
}
