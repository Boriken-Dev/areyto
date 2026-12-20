import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/player/progress.dart';
import 'package:areyto_app/strings.dart';
import 'package:areyto_app/targets/registry.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/fake_api.dart';

Widget host(Widget child) => MaterialApp(
  home: Scaffold(body: SizedBox(width: 800, height: 600, child: child)),
);

List<int?> positions(FakeApi api) => [for (final (_, s) in api.written) s.positionMs];

void main() {
  testWidgets('a place in play is written every 30 s, at once on pause and close, and never unmoved', (tester) async {
    final item = fakeItem(
      'a',
      'broad',
      shape: const Shape(temporality: 'recorded', structure: 'stream', stream: StreamShape(durationMs: 600000)),
    ).listed(state: const UserState(favourite: true, rating: 4, played: 1));
    final api = FakeApi(items: [item]);
    final keeper = ProgressKeeper(api: api, item: item);

    for (var s = 0; s <= 40; s++) {
      keeper.position(Duration(seconds: s));
      await tester.pump(const Duration(seconds: 1));
    }
    expect(positions(api), [29000], reason: 'one write in the first 30 s of play, the place then');

    keeper.position(const Duration(seconds: 41), playing: false);
    await tester.pump();
    expect(positions(api), [29000, 41000], reason: 'a pause writes at once');

    keeper.pause();
    await keeper.close();
    await tester.pump(const Duration(minutes: 2));
    expect(positions(api), [29000, 41000], reason: 'an unmoved place is not written again');

    final (ref, last) = api.written.last;
    expect(ref, 'a');
    expect((last.favourite, last.rating, last.played), (true, 4, 1), reason: 'the rest of the state is kept');
  });

  testWidgets('a reader\'s place is written when it closes, not on every turn', (tester) async {
    final item = fakeItem(
      'b',
      'tall',
      shape: const Shape(temporality: 'static', structure: 'sequence', sequence: SequenceShape(count: 10)),
    );
    final api = FakeApi(items: [item]);
    final keeper = ProgressKeeper(api: api, item: item);
    keeper
      ..unit(1)
      ..unit(2)
      ..unit(3);
    await tester.pump(const Duration(seconds: 5));
    expect(api.written, isEmpty);
    await keeper.close();
    expect([for (final (_, s) in api.written) s.unit], [3]);
    await tester.pump(const Duration(minutes: 1));
    expect(api.written, hasLength(1));
  });

  testWidgets('the reader opens at the person\'s unit, and its place is written when the player closes', (
    tester,
  ) async {
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final item = fakeItem(
      'p',
      'tall',
      shape: const Shape(temporality: 'static', structure: 'sequence', sequence: SequenceShape(count: 6)),
    ).listed(state: const UserState(unit: 2));
    final api = FakeApi(
      items: [item],
      offers: const [Offer(target: 'reader', title: 'Reader', mode: 'render', fit: Fit(direct: true))],
    );
    await tester.pumpWidget(host(ItemPlayer(item: item, registry: TargetRegistry.standard(), api: api)));
    await tester.pump();
    await tester.pump();
    expect(find.text(strings.pageOf(3, 6)), findsOneWidget, reason: 'opened at the unit the person reached');

    await tester.tap(find.byTooltip(strings.next));
    await tester.pump();
    expect(api.written, isEmpty);

    await tester.pumpWidget(const SizedBox());
    await tester.pump();
    expect([for (final (ref, s) in api.written) (ref, s.unit)], [('p', 3)]);
  });
}
