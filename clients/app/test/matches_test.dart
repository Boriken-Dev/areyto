import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/sections/item.dart';
import 'package:areyto_app/strings.dart';
import 'package:areyto_app/targets/picture.dart';
import 'package:areyto_app/targets/registry.dart';
import 'package:areyto_app/targets/system.dart';
import 'package:areyto_app/theme.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/fake_api.dart';
import 'support/player.dart';

final TargetRegistry playing = TargetRegistry([SystemTarget(), const PictureTarget()]);

const ItemMatch pending = ItemMatch(
  provider: 'lookup-one',
  state: 'pending',
  candidates: [
    MatchCandidate(key: 'k1', title: 'The Thing', year: 1982, confidence: 60, pictured: true),
    MatchCandidate(key: 'k2', title: 'The Thing', year: 2011, confidence: 60),
  ],
);

const ItemMatch linked = ItemMatch(
  provider: 'lookup-two',
  state: 'linked',
  key: 'z9',
  candidates: [MatchCandidate(key: 'z9', title: 'The Thing', year: 1982, confidence: 100)],
);

Future<FakeApi> showPage(WidgetTester tester, {required bool mayChoose, Size size = const Size(390, 844)}) async {
  tester.view.physicalSize = size;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  final item = fakeItem('w', 'tall', title: 'the thing', art: const ['poster']);
  final api = FakeApi(
    items: [item],
    values: {
      'w': const [
        FacetValue(facet: 'year', value: 1982),
        FacetValue(facet: 'rating', value: 8.16, source: 'metadata:lookup-two'),
        FacetValue(facet: 'age_rating', value: 'R', source: 'metadata:lookup-two'),
        FacetValue(facet: 'summary', value: 'Ice and fear.', source: 'metadata:lookup-two'),
      ],
    },
  );
  api.peopleLists['w'] = const [
    Credit(name: 'Kurt Russell', role: 'actor', character: 'MacReady'),
    Credit(name: 'John Carpenter', role: 'director'),
  ];
  api.noticeLists['w'] = const ['This product uses a service but is not endorsed by it.'];
  api.matchAnswers['w'] = ItemMatches(matches: const [pending, linked], mayChoose: mayChoose);
  await tester.pumpWidget(
    MaterialApp(
      theme: mediaTheme(),
      home: ItemPage(item: item, api: api, registry: playing, catalog: fakeCatalog),
    ),
  );
  await tester.pumpAndSettle();
  return api;
}

/// Scrolls the page until [target] is built, then brings it on screen.
Future<void> reach(WidgetTester tester, Finder target) async {
  await tester.scrollUntilVisible(target, 200, scrollable: find.byType(Scrollable).first);
  await tester.ensureVisible(target);
  await tester.pumpAndSettle();
}

void main() {
  setUp(standInPlayers);

  testWidgets('the page shows people, ratings and the notice its metadata asks for', (tester) async {
    await showPage(tester, mayChoose: false);
    final facts = tester.widget<Text>(find.byKey(const ValueKey('item-facts'))).data!;
    expect(facts, contains('rated 8.2/10'));
    expect(facts, contains('R'));
    await reach(tester, find.text('Kurt Russell'));
    expect(find.text('MacReady'), findsOneWidget);
    expect(find.text('Director'), findsOneWidget);
    await reach(tester, find.byKey(const ValueKey('item-notices')));
    expect(find.textContaining('not endorsed'), findsOneWidget);
  });

  testWidgets('a pending match is shown with years and a picture, and picked by a person who may', (tester) async {
    final api = await showPage(tester, mayChoose: true);
    final first = find.byKey(const ValueKey('candidate:lookup-one:0'));
    await reach(tester, first);
    expect(find.text(strings.isThis), findsOneWidget);
    expect(find.textContaining('1982'), findsWidgets);
    expect(find.textContaining('2011'), findsOneWidget);
    final pictures = tester.widgetList<Image>(find.descendant(of: first, matching: find.byType(Image)));
    expect(pictures, isNotEmpty, reason: 'a candidate with a picture shows it');
    await tester.tap(first);
    await tester.pumpAndSettle();
    expect(api.asked, contains('choose w lookup-one k1'));
  });

  testWidgets('none of these declines, and a match made can be searched again', (tester) async {
    final api = await showPage(tester, mayChoose: true);
    final none = find.byKey(const ValueKey('match-none:lookup-one'));
    await reach(tester, none);
    await tester.tap(none);
    await tester.pumpAndSettle();
    expect(api.asked, contains('choose w lookup-one none'));
    final again = find.byKey(const ValueKey('match-again:lookup-two'));
    await reach(tester, again);
    expect(find.textContaining('Matched by lookup-two as The Thing (1982)'), findsOneWidget);
    await tester.tap(again);
    await tester.pumpAndSettle();
    expect(api.asked, contains('choose w lookup-two again'));
  });

  testWidgets('without the right to change metadata, candidates are shown and not offered', (tester) async {
    final api = await showPage(tester, mayChoose: false);
    final first = find.byKey(const ValueKey('candidate:lookup-one:0'));
    await reach(tester, first);
    await tester.tap(first);
    await tester.pumpAndSettle();
    expect(api.asked.where((a) => a.startsWith('choose')), isEmpty);
    expect(find.byKey(const ValueKey('match-none:lookup-one')), findsNothing);
    expect(find.byKey(const ValueKey('match-again:lookup-two')), findsNothing);
  });

  testWidgets('a refused choice says so', (tester) async {
    final api = await showPage(tester, mayChoose: true);
    api.refuseChoice = 403;
    final first = find.byKey(const ValueKey('candidate:lookup-one:1'));
    await reach(tester, first);
    await tester.tap(first);
    await tester.pump();
    expect(find.text(strings.notAllowed), findsOneWidget);
  });

  testWidgets('a choice the node fails on is said in the app\'s words', (tester) async {
    final api = await showPage(tester, mayChoose: true);
    api.refuseChoice = 500;
    final first = find.byKey(const ValueKey('candidate:lookup-one:1'));
    await reach(tester, first);
    await tester.tap(first);
    await tester.pump();
    expect(find.text(strings.nodeFailed), findsOneWidget);
  });
}
