import 'dart:async';

import 'package:areyto_app/api/api.dart';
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

Item film({UserState? state}) => fakeItem(
  'a',
  'broad',
  shape: const Shape(temporality: 'recorded', structure: 'stream', stream: StreamShape(durationMs: 100000)),
  state: state,
);

/// What the node keeps of `a`, which the listing of [film] did not carry.
const UserState marked = UserState(positionMs: 50000, played: 2, favourite: true, rating: 4, hidden: true);

(int, int?, bool, int?, bool) rest(UserState s) => (s.played, s.positionMs, s.favourite, s.rating, s.hidden);

/// Refuses [call] the first time it is made, as [status].
void refuseOnce(FakeApi api, String call, int status) {
  var refused = false;
  api.refuse = (c) {
    if (c != call || refused) return null;
    refused = true;
    return ApiRefusal(status, 'refused');
  };
}

void main() {
  testWidgets('a place in play is written every 30 s, at once on pause and close, and never unmoved', (tester) async {
    final item = fakeItem(
      'a',
      'broad',
      shape: const Shape(temporality: 'recorded', structure: 'stream', stream: StreamShape(durationMs: 600000)),
    ).listed(state: const UserState(favourite: true, rating: 4, played: 1));
    final api = FakeApi(items: [item])..states['a'] = item.state!;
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
    expect(api.places.every((p) => !p.$4), isTrue);
    expect(api.asked, isNot(contains('state a')), reason: 'the whole state is not written');
    expect(keeper.state.lastPlayed, api.now, reason: 'the node dates the place');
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
    final api = FakeApi(items: [item])..states['a'] = item.state!;
    final keeper = ProgressKeeper(api: api, item: item);
    keeper.position(const Duration(seconds: 97));
    await tester.pump();
    keeper.position(const Duration(seconds: 99));
    keeper.position(const Duration(seconds: 100), playing: false);
    await tester.pump(const Duration(seconds: 3));
    expect(api.places, [('a', null, null, true)], reason: 'counted once');
    final (_, done) = api.written.single;
    expect((done.played, done.positionMs, done.unit, done.favourite), (3, null, null, true));
    expect(keeper.state, done, reason: "the node's answer is the state");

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

  testWidgets('a place written for an item listed with no state takes nothing else away', (tester) async {
    final item = film();
    final api = FakeApi(items: [item])..states['a'] = marked;
    final keeper = ProgressKeeper(api: api, item: item);
    keeper.position(const Duration(seconds: 10), playing: false);
    await tester.pump();
    expect(rest(api.states['a']!), (2, 10000, true, 4, true));
    expect(rest(keeper.state), (2, 10000, true, 4, true), reason: 'the answer is the state from then on');

    keeper.position(const Duration(seconds: 98));
    await tester.pump();
    expect(rest(api.states['a']!), (3, null, true, 4, true));
    await keeper.close();
  });

  for (final kept in [true, false]) {
    for (final older in [false, true]) {
      testWidgets('an end ${kept ? 'whose answer was lost' : 'the node did not keep'} is counted once'
          '${older ? ' by a node with no route for a place' : ''}', (tester) async {
        final item = film();
        final api = FakeApi(items: [item])
          ..states['a'] = marked
          ..hasPlaceRoute = !older;
        final write = older ? 'put' : 'place';
        refuseOnce(api, kept ? '$write-answer a' : '${older ? 'put-state' : 'place'} a', 0);
        final keeper = ProgressKeeper(api: api, item: item);
        keeper.finished();
        await tester.pump();
        expect(api.states['a']!.played, kept ? 3 : 2);

        keeper.pause();
        await keeper.close();
        await tester.pump();
        expect(rest(api.states['a']!), (3, null, true, 4, true));
        expect(api.written, hasLength(1), reason: 'the end is kept by one write');
      });
    }
  }

  testWidgets('the place after an end the node did not keep follows it', (tester) async {
    final item = film();
    final api = FakeApi(items: [item])..states['a'] = marked;
    refuseOnce(api, 'place a', 503);
    final keeper = ProgressKeeper(api: api, item: item);
    keeper.finished();
    await tester.pump();
    keeper.position(const Duration(seconds: 10), playing: false);
    await tester.pump();
    expect([for (final (_, at, _, end) in api.places) (at, end)], [(null, true), (10000, false)]);
    expect(rest(api.states['a']!), (3, 10000, true, 4, true));
    await keeper.close();
  });

  testWidgets('a place moved while a write was on its way stays, and is written after it', (tester) async {
    final item = film();
    final api = FakeApi(items: [item])..states['a'] = marked;
    final first = Completer<void>();
    api.answerAfter = (call) => call == 'place a' && !first.isCompleted ? first.future : null;
    final keeper = ProgressKeeper(api: api, item: item);
    keeper.position(const Duration(seconds: 10), playing: false);
    await tester.pump();
    keeper.position(const Duration(seconds: 20), playing: false);
    await tester.pump();
    expect(api.asked.where((c) => c == 'place a'), hasLength(1), reason: 'one write at a time');
    first.complete();
    await tester.pump();
    expect([for (final p in api.places) p.$2], [10000, 20000]);
    expect(keeper.state.positionMs, 20000);
    await keeper.close();
  });

  testWidgets('a node with no route for a place gets the whole state it keeps, the place changed', (tester) async {
    final item = film();
    final api = FakeApi(items: [item])
      ..states['a'] = marked
      ..hasPlaceRoute = false;
    final keeper = ProgressKeeper(api: api, item: item, clock: () => DateTime.utc(2026, 1, 2, 3, 4, 5));
    keeper.position(const Duration(seconds: 10), playing: false);
    await tester.pump();
    keeper.position(const Duration(seconds: 20), playing: false);
    await tester.pump();
    expect(rest(api.states['a']!), (2, 20000, true, 4, true));
    expect(api.states['a']!.lastPlayed, '2026-01-02T03:04:05Z');
    expect(api.asked.where((c) => c == 'place a'), hasLength(1), reason: 'the route is asked for once');
    await keeper.close();
  });

  testWidgets('a node whose state cannot be read is not written a state made of nothing', (tester) async {
    final item = film();
    final api = FakeApi(items: [item])
      ..states['a'] = marked
      ..hasPlaceRoute = false
      ..refuse = (call) => call == 'state a' ? const ApiRefusal(503, 'busy') : null;
    final keeper = ProgressKeeper(api: api, item: item);
    keeper.position(const Duration(seconds: 10), playing: false);
    await tester.pump();
    keeper.finished();
    await tester.pump();
    await keeper.close();
    expect(api.written, isEmpty);
    expect(api.states['a'], marked);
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
