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
    final keeper = ProgressKeeper(api: api, item: item, clock: () => DateTime.utc(2026, 12, 22, 9, 30, 5));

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
    expect(last.lastPlayed, '2026-12-22T09:30:05Z', reason: 'every place written says when');
  });

  testWidgets('a place that settles is written 2 s after it stops moving', (tester) async {
    final item = fakeItem(
      'a',
      'broad',
      shape: const Shape(temporality: 'recorded', structure: 'stream', stream: StreamShape(durationMs: 600000)),
    );
    final api = FakeApi(items: [item]);
    final keeper = ProgressKeeper(api: api, item: item);
    keeper.position(const Duration(seconds: 100), playing: false);
    await tester.pump();
    api.written.clear();
    keeper
      ..position(const Duration(seconds: 200))
      ..position(const Duration(seconds: 210));
    await tester.pump(const Duration(milliseconds: 1500));
    expect(api.written, isEmpty);
    await tester.pump(const Duration(milliseconds: 600));
    expect(positions(api), [210000]);
    await keeper.close();
  });

  testWidgets('reaching the end raises played once, sets when, and clears the place', (tester) async {
    final item = fakeItem(
      'a',
      'broad',
      shape: const Shape(temporality: 'recorded', structure: 'stream', stream: StreamShape(durationMs: 100000)),
    ).listed(state: const UserState(positionMs: 50000, played: 2, favourite: true));
    final api = FakeApi(items: [item]);
    final keeper = ProgressKeeper(api: api, item: item, clock: () => DateTime.utc(2026, 1, 2, 3, 4, 5));
    keeper.position(const Duration(seconds: 97));
    await tester.pump();
    keeper.position(const Duration(seconds: 99));
    keeper.position(const Duration(seconds: 100), playing: false);
    await tester.pump(const Duration(seconds: 3));
    expect(api.written, hasLength(1), reason: 'counted once');
    final (_, done) = api.written.single;
    expect((done.played, done.positionMs, done.unit, done.favourite), (3, null, null, true));
    expect(done.lastPlayed, '2026-01-02T03:04:05Z');

    keeper.position(const Duration(seconds: 10), playing: false);
    await tester.pump();
    expect(positions(api), [null, 10000], reason: 'begun again, its place is kept again');
    await keeper.close();
  });

  testWidgets('a sequence\'s last unit is its end', (tester) async {
    final item = fakeItem(
      'b',
      'tall',
      shape: const Shape(temporality: 'static', structure: 'sequence', sequence: SequenceShape(count: 4)),
    );
    final api = FakeApi(items: [item]);
    final keeper = ProgressKeeper(api: api, item: item);
    keeper.unit(3);
    await tester.pump();
    expect([for (final (_, s) in api.written) (s.unit, s.played)], [(null, 1)]);
    await keeper.close();
  });

  testWidgets('a reader\'s place is written once it settles, not on every turn', (tester) async {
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
    await tester.pump(const Duration(seconds: 1));
    expect(api.written, isEmpty);
    await tester.pump(const Duration(seconds: 2));
    expect([for (final (_, s) in api.written) s.unit], [3]);
    await keeper.close();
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
