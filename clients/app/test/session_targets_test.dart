import 'dart:typed_data';
import 'dart:ui' as ui;

import 'package:areyto_app/api/api.dart';
import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/strings.dart';
import 'package:areyto_app/targets/records.dart';
import 'package:areyto_app/targets/registry.dart';
import 'package:areyto_app/targets/session.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/fake_api.dart';

Widget host(Widget child) => MaterialApp(
  home: Scaffold(body: SizedBox(width: 800, height: 600, child: child)),
);

List<Map<String, Object?>> table(int from, int to) => [
  for (var i = from; i < to; i++) {'n': i, 'from': 'h$i'},
];

Iterable<String> rowsAsked(FakeApi api) => api.asked.where((a) => a.startsWith('rows '));

/// A node that cannot be reached when asked to start a session.
class NoSession extends FakeApi {
  NoSession({super.items, super.offers});

  @override
  Future<String> play(
    String ref, {
    required String target,
    String destination = '',
    Duration? start,
    bool paused = false,
  }) async => throw const ApiRefusal(0, 'ClientException with SocketException');
}

void main() {
  test('bgrx pixels become opaque RGBA', () {
    expect(bgrxToRgba(Uint8List.fromList([1, 2, 3, 0, 4, 5, 6, 9])), [3, 2, 1, 255, 6, 5, 4, 255]);
  });

  test('a page larger than the node renders is asked at the most it renders, in the same shape', () {
    final (w, h) = pagePixelsFor(const Size(10000, 5000));
    expect(w * h, lessThanOrEqualTo(nodeMostPixels));
    expect(w / h, closeTo(2, 0.01));
    expect(pagePixelsFor(const Size(300.4, 200.6)), (300, 201));
  });

  testWidgets('a live session\'s rows are read a page at a time, columns from their keys, and followed', (
    tester,
  ) async {
    final api = FakeApi()..rowTable.addAll(table(0, 250));
    final rows = SessionRows(api: api, session: 's1', live: true, every: const Duration(seconds: 1));
    await tester.pumpWidget(host(RecordsView(source: rows, live: true)));
    for (var i = 0; i < 10; i++) {
      await tester.pump(const Duration(milliseconds: 50));
    }

    expect(find.text('n'), findsOneWidget);
    expect(find.text('from'), findsOneWidget);
    expect(rowsAsked(api), ['rows s1 0 100', 'rows s1 100 100', 'rows s1 200 100']);
    expect(find.text('h249'), findsOneWidget, reason: 'the newest row is in view');

    api.rowTable.addAll(table(250, 260));
    await tester.pump(const Duration(seconds: 1));
    for (var i = 0; i < 5; i++) {
      await tester.pump(const Duration(milliseconds: 50));
    }
    expect(rowsAsked(api).last, 'rows s1 250 100', reason: 'a short page is asked again while live');
    expect(find.text('h259'), findsOneWidget);

    await tester.pumpWidget(const SizedBox());
    rows.dispose();
  });

  testWidgets('a recorded session\'s rows are read as the table scrolls and end at the first short page', (
    tester,
  ) async {
    final api = FakeApi()..rowTable.addAll(table(0, 150));
    final rows = SessionRows(api: api, session: 's1');
    await tester.pumpWidget(host(RecordsView(source: rows)));
    await tester.pumpAndSettle();
    expect(rowsAsked(api), ['rows s1 0 100'], reason: 'nothing past what is in view');

    for (var i = 0; i < 4; i++) {
      await tester.drag(find.byType(ListView), const Offset(0, -3000));
      await tester.pumpAndSettle();
    }
    expect(rowsAsked(api), ['rows s1 0 100', 'rows s1 100 100']);
    expect(find.text('h149'), findsOneWidget);

    await tester.pump(const Duration(seconds: 5));
    expect(rowsAsked(api), hasLength(2), reason: 'a recorded session ends at its short page');
    await tester.pumpWidget(const SizedBox());
    rows.dispose();
  });

  testWidgets('the node\'s records target plays in a session, draws its rows and stops it when closed', (tester) async {
    final item = fakeItem(
      'r',
      'even',
      shape: const Shape(temporality: 'recorded', structure: 'stream'),
    );
    final api = FakeApi(
      items: [item],
      offers: const [Offer(target: 'table', title: 'Table', mode: 'render', fit: Fit(plays: true))],
    )..rowTable.addAll(table(0, 3));
    await tester.pumpWidget(host(ItemPlayer(item: item, registry: TargetRegistry.standard(), api: api)));
    await tester.pumpAndSettle();

    expect(api.asked, contains('play r table'));
    expect(find.text('h2'), findsOneWidget);
    await tester.pumpWidget(const SizedBox());
    await tester.pump();
    expect(api.asked.last, 'stop s1');
  });

  testWidgets('a node target says in the node\'s words how it will play there', (tester) async {
    final item = fakeItem(
      'r',
      'even',
      shape: const Shape(temporality: 'recorded', structure: 'stream'),
    );
    final api = FakeApi(
      items: [item],
      offers: [
        Offer.of({
          'target': 'lab',
          'title': 'Lab network',
          'mode': 'replay',
          'fit': {
            'ask': {'takes': <Object>[]},
          },
          'notice': 'the node will prepare video/mp4',
        }),
        Offer.of({
          'target': 'spare',
          'title': 'Spare port',
          'mode': 'replay',
          'fit': {'reason': 'nothing goes out there'},
        }),
      ],
    );
    await tester.pumpWidget(host(ItemPlayer(item: item, registry: TargetRegistry.standard(), api: api)));
    await tester.pumpAndSettle();

    final chip = find.widgetWithText(ActionChip, 'Lab network');
    expect(
      tester.widget<Tooltip>(find.ancestor(of: chip, matching: find.byType(Tooltip)).first).message,
      'the node will prepare video/mp4',
    );
    expect(find.widgetWithText(ActionChip, 'Spare port'), findsNothing);
    await tester.pumpWidget(const SizedBox());
  });

  testWidgets('a session the node does not start is said in the app\'s words', (tester) async {
    final item = fakeItem(
      'r',
      'even',
      shape: const Shape(temporality: 'recorded', structure: 'stream'),
    );
    final api = NoSession(
      items: [item],
      offers: const [Offer(target: 'lab', title: 'Lab network', mode: 'replay', fit: Fit(plays: true))],
    );
    await tester.pumpWidget(host(ItemPlayer(item: item, registry: TargetRegistry.standard(), api: api)));
    await tester.pumpAndSettle();
    await tester.tap(find.widgetWithText(ActionChip, 'Lab network'));
    await tester.pumpAndSettle();
    expect(find.text(strings.nodeUnreachable), findsOneWidget);
    expect(find.textContaining('SocketException'), findsNothing);
  });

  testWidgets('the node\'s pages target draws a session\'s page through the picture path', (tester) async {
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final item = fakeItem(
      'p',
      'tall',
      shape: const Shape(temporality: 'static', structure: 'sequence', sequence: SequenceShape(count: 3)),
    );
    final api = FakeApi(
      items: [item],
      offers: const [Offer(target: 'reader', title: 'Reader', mode: 'render', fit: Fit(plays: true))],
    );
    await tester.pumpWidget(host(ItemPlayer(item: item, registry: TargetRegistry.standard(), api: api)));
    await tester.pump();
    await tester.pump();
    await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 300)));
    await tester.pump();

    expect(api.asked, contains('play p reader'));
    final asked = api.asked.firstWhere((a) => a.startsWith('page s1 0 '), orElse: () => '');
    expect(asked, isNotEmpty, reason: 'the first page is asked of the session');
    final [_, _, _, w, h] = asked.split(' ');
    final drawn = find.descendant(of: find.byKey(const ValueKey('page:0')), matching: find.byType(RawImage));
    expect(drawn, findsOneWidget);
    final image = tester.widget<RawImage>(drawn).image;
    expect(image, isNotNull);
    expect((image!.width, image.height), (int.parse(w), int.parse(h)));
    final bytes = await tester.runAsync(() => image.toByteData(format: ui.ImageByteFormat.rawRgba));
    expect(bytes!.buffer.asUint8List(0, 4), [30, 20, 0, 255]);

    await tester.pumpWidget(const SizedBox());
    await tester.pump();
    expect(api.asked.last, 'stop s1');
  });
}
