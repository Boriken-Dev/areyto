import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/theme.dart';
import 'package:areyto_app/views/card.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/fake_api.dart';

Future<void> show(WidgetTester tester, List<Item> items, {Size size = const Size(1400, 900), Widget? footer}) async {
  tester.view.physicalSize = size;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    MaterialApp(
      theme: mediaTheme(),
      home: Scaffold(
        body: CardView(
          items: items,
          catalog: fakeCatalog,
          api: FakeApi(items: items),
          footer: footer,
        ),
      ),
    ),
  );
  await tester.pump();
}

void main() {
  test('cards fill rows in order, a wide one that does not fit beginning the next', () {
    expect(cardRows(const [], 4), isEmpty);
    expect(cardRows(const [1, 1, 1, 1, 1], 4), const [(0, 4), (4, 5)]);
    expect(cardRows(const [1, 1, 1, 2, 1], 4), const [(0, 3), (3, 5)]);
    expect(cardRows(const [2, 2, 2], 4), const [(0, 2), (2, 3)]);
    expect(cardRows(const [1, 1], 1), const [(0, 1), (1, 2)]);
  });

  for (final size in const [Size(390, 844), Size(1400, 900)]) {
    testWidgets('only the cards near the view are built, however many there are ($size)', (tester) async {
      Future<int> built(int count) async {
        await show(tester, [for (var i = 0; i < count; i++) fakeItem('t$i', 'tall')], size: size);
        return find.byType(MediaCard, skipOffstage: false).evaluate().length;
      }

      final few = await built(200);
      expect(few, lessThan(100));
      expect(await built(5000), few);
    });
  }

  testWidgets('every card is reached by scrolling, then what follows the last', (tester) async {
    await show(tester, [
      for (var i = 0; i < 300; i++) fakeItem('t$i', i % 7 == 0 ? 'broad' : 'tall'),
    ], footer: const SizedBox(key: ValueKey('after'), height: 40));
    final seen = <String>{};
    for (var i = 0; i < 400 && find.byKey(const ValueKey('after')).evaluate().isEmpty; i++) {
      seen.addAll([for (final c in tester.widgetList<MediaCard>(find.byType(MediaCard))) c.item.ref]);
      await tester.drag(find.byType(CardView), const Offset(0, -500));
      await tester.pump();
    }
    seen.addAll([for (final c in tester.widgetList<MediaCard>(find.byType(MediaCard))) c.item.ref]);
    expect(find.byKey(const ValueKey('after')), findsOneWidget);
    expect(seen, hasLength(300));
  });
}
