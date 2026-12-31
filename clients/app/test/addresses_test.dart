import 'dart:async';
import 'dart:convert';

import 'package:areyto_app/api/api.dart';
import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/player/player_page.dart';
import 'package:areyto_app/routes.dart';
import 'package:areyto_app/sections/item.dart';
import 'package:areyto_app/strings.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/app.dart';
import 'support/fake_api.dart';

/// An item's ref as the node makes it: its id as base64url without padding.
String refOf(String id) => base64Url.encode(utf8.encode(id)).replaceAll('=', '');

/// What the tab is called.
String tabTitle(WidgetTester tester) => tester.widget<Title>(find.byType(Title).last).title;

/// How far the section [id] is scrolled.
double scrolled(WidgetTester tester, String id) => tester
    .state<ScrollableState>(
      find.descendant(of: find.byKey(ValueKey('section:$id')), matching: find.byType(Scrollable)).first,
    )
    .position
    .pixels;

/// A node whose libraries are listed only once [listed] completes.
class SlowLibraries extends FakeApi {
  final listed = Completer<void>();

  @override
  Future<List<LibraryInfo>> libraries({Future<void>? cancel}) async {
    await listed.future;
    return super.libraries(cancel: cancel);
  }
}

Future<void> wide(WidgetTester tester) async {
  tester.view.physicalSize = const Size(1200, 800);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
}

FakeApi many() => FakeApi(items: [for (var i = 0; i < 60; i++) fakeItem('i$i', 'even', title: 'Item $i')]);

void main() {
  test('every page\'s address reads back as that page', () {
    const routes = <AppRoute>[
      SectionRoute(SectionRoute.home),
      SectionRoute(SectionRoute.everything),
      SectionRoute('library:films'),
      SectionRoute(
        'library:a b/c?d#e',
        list: ListState(
          view: 'list',
          picked: ['year:1999', 'maker:"A & B" #1', 'layer:a/b'],
          sort: 'year',
          descending: true,
          hidden: true,
          text: 'north star',
        ),
      ),
      SectionRoute(SectionRoute.everything, list: ListState(sort: '')),
      SectionRoute(SectionRoute.everything, list: ListState(sort: 'title')),
      ItemRoute('bGliOnNyYzph'),
      ItemRoute('bGliOnNyYzph', play: true),
      SearchRoute(),
      SearchRoute('year:1999 north & south?'),
    ];
    for (final route in routes) {
      final written = route.address.toString();
      expect(AppRoute.parse(Uri.parse(written)), route, reason: written);
    }
    expect(const SectionRoute(SectionRoute.home).address.toString(), '/');
    expect(const ItemRoute('x', play: true).address.toString(), '/item/x/play');
    expect(AppRoute.parse(Uri.parse('/no/such/page')), isA<UnknownRoute>());
  });

  test('an item\'s id survives its address whatever it holds', () {
    for (final id in ['lib:src:a/b', 'lib:src:100%', 'lib:src:#1?x=y', 'lib:src:a b', 'lib:src:ñandú/東京/Ὀδύσσεια']) {
      final written = ItemRoute(refOf(id)).address.toString();
      final read = AppRoute.parse(Uri.parse(written)) as ItemRoute;
      final padded = read.ref.padRight((read.ref.length + 3) ~/ 4 * 4, '=');
      expect(utf8.decode(base64Url.decode(padded)), id, reason: written);
      expect(written, isNot(contains('%')), reason: 'a ref needs no escaping');
    }
  });

  testWidgets('opening an item adds a history entry; back returns to the list where it was scrolled', (tester) async {
    await wide(tester);
    final address = TestPageAddress('/all');
    await tester.pumpWidget(catalogApp(api: many(), address: address));
    await tester.pumpAndSettle();
    await tester.drag(find.byKey(const ValueKey('card:i0')), const Offset(0, -500));
    await tester.pumpAndSettle();
    final at = scrolled(tester, 'all');
    expect(at, greaterThan(100));

    final card = find.byKey(const ValueKey('card:i20'));
    await tester.ensureVisible(card);
    await tester.pumpAndSettle();
    final before = scrolled(tester, 'all');
    await tester.tap(card);
    await tester.pumpAndSettle();
    expect(find.byType(ItemPage), findsOneWidget);
    expect(address.routes, ['/all', '>/item/i20']);
    expect(tabTitle(tester), strings.titled('Item 20'));

    address.personBack();
    await tester.pumpAndSettle();
    expect(find.byType(ItemPage), findsNothing);
    expect(scrolled(tester, 'all'), before);
    expect(tabTitle(tester), strings.titled(strings.everything));

    address.personForward();
    await tester.pumpAndSettle();
    expect(find.byType(ItemPage), findsOneWidget);

    // Back in the app is back in the browser: forward still leads to the item, and no entry is added.
    await tester.tap(find.byType(BackButton));
    await tester.pumpAndSettle();
    expect(find.byType(ItemPage), findsNothing);
    expect(address.routes, ['>/all', '/item/i20']);
    expect(scrolled(tester, 'all'), before);
  });

  testWidgets('choosing a section is an entry of its own, which back leaves again', (tester) async {
    await wide(tester);
    final address = TestPageAddress();
    await tester.pumpWidget(catalogApp(api: many(), address: address));
    await tester.pumpAndSettle();
    await tester.tap(find.descendant(of: find.byType(NavigationRail), matching: find.text(strings.everything)));
    await tester.pumpAndSettle();
    expect(address.routes, ['/', '>/all']);
    expect(find.byKey(const ValueKey('card:i0')), findsOneWidget);
    address.personBack();
    await tester.pumpAndSettle();
    expect(tabTitle(tester), strings.appName);
    expect(
      tester.widget<NavigationRail>(find.byType(NavigationRail)).selectedIndex,
      0,
      reason: 'the home is shown again',
    );
  });

  testWidgets('the view, the order and what is listed are in the address, replacing its entry; a reload keeps them', (
    tester,
  ) async {
    await wide(tester);
    final address = TestPageAddress('/all');
    await tester.pumpWidget(
      catalogApp(
        api: FakeApi(views: const ['card', 'list']),
        address: address,
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('view-tab:list')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('sort-filter')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('sort:')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('show-hidden')));
    await tester.pumpAndSettle();
    expect(address.routes, hasLength(1), reason: 'no entry per choice');
    final shown = Uri.parse(address.route);
    expect(shown.path, '/all');
    expect(shown.queryParameters, {'view': 'list', 'sort': 'title', 'hidden': '1'});

    final again = FakeApi(views: const ['card', 'list']);
    await tester.pumpWidget(const SizedBox());
    await tester.pumpWidget(catalogApp(api: again, address: address));
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('list-row:a')), findsOneWidget, reason: 'the list view');
    expect(again.asked.where((a) => a.startsWith('items ')).last, contains('visibility:any'));
  });

  testWidgets('the terms an address picks are the list\'s filters', (tester) async {
    await wide(tester);
    final api = FakeApi();
    final address = TestPageAddress('/all?f=year%3A1999&f=maker%3A%22A+B%22&q=north');
    await tester.pumpWidget(catalogApp(api: api, address: address));
    await tester.pumpAndSettle();
    final asked = api.asked.where((a) => a.startsWith('items ')).last;
    expect(asked, contains('year:1999'));
    expect(asked, contains('maker:"A B"'));
    expect(asked, contains('north'));
    expect(asked, isNot(contains('-parent:exists')), reason: 'a filtered list is no longer the top of the catalog');
  });

  testWidgets('typing in the search adds no entry per key, and its text is in the address', (tester) async {
    final address = TestPageAddress();
    await tester.pumpWidget(catalogApp(api: FakeApi(), address: address));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('search')));
    await tester.pumpAndSettle();
    for (final typed in ['n', 'no', 'nor', 'north']) {
      await tester.enterText(find.byKey(const ValueKey('search-field')), typed);
      await tester.pump();
    }
    await tester.pumpAndSettle();
    expect(address.routes, ['/', '>/search?q=north']);
    expect(tabTitle(tester), strings.titled(strings.searchTitled('north')));

    await tester.pumpWidget(const SizedBox());
    await tester.pumpWidget(catalogApp(api: FakeApi(), address: address));
    await tester.pumpAndSettle();
    expect(find.text('north'), findsOneWidget);
    expect(find.byKey(const ValueKey('card:a')), findsOneWidget, reason: 'the search is made again');
  });

  testWidgets('a reload stays on the item; back from it goes home without leaving the app', (tester) async {
    final api = FakeApi();
    final address = TestPageAddress('/item/b');
    await tester.pumpWidget(catalogApp(api: api, address: address));
    await tester.pumpAndSettle();
    expect(find.byType(ItemPage), findsOneWidget);
    expect(api.asked, contains('item b'));
    expect(tabTitle(tester), strings.titled('b'));

    await tester.tap(find.byType(BackButton));
    await tester.pumpAndSettle();
    expect(find.byType(ItemPage), findsNothing);
    expect(address.routes, ['>/'], reason: 'the entry names the home now; none was added');
  });

  testWidgets('after a reload, back in the app is back in the browser, and no two pages are gone round', (
    tester,
  ) async {
    final address = TestPageAddress();
    await tester.pumpWidget(catalogApp(api: many(), address: address));
    await tester.pumpAndSettle();
    address.type('/item/i0');
    await tester.pumpAndSettle();
    await tester.pumpWidget(const SizedBox());
    await tester.pumpWidget(catalogApp(api: many(), address: address));
    await tester.pumpAndSettle();
    expect(find.byType(ItemPage), findsOneWidget);

    await tester.tap(find.byType(BackButton));
    await tester.pumpAndSettle();
    expect(address.routes, ['>/', '/item/i0'], reason: 'gone back, not written over');
    expect(find.byType(ItemPage), findsNothing);
    address.personForward();
    await tester.pumpAndSettle();
    expect(find.byType(ItemPage), findsOneWidget);
    address.personBack();
    await tester.pumpAndSettle();
    expect(find.byType(ItemPage), findsNothing);
    expect(address.routes, ['>/', '/item/i0']);
  });

  testWidgets('a sheet closes at the browser\'s Back, and the address stays', (tester) async {
    tester.view.physicalSize = const Size(390, 844);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final address = TestPageAddress();
    await tester.pumpWidget(catalogApp(api: many(), address: address));
    await tester.pumpAndSettle();
    await tester.tap(find.text(strings.everything));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('sort-filter')));
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('sort:')), findsOneWidget);
    address.personBack();
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('sort:')), findsNothing);
    expect(address.routes, ['/', '>/all']);
  });

  testWidgets('the system\'s Back closes a menu before it leaves the app', (tester) async {
    await wide(tester);
    await tester.pumpWidget(catalogApp(api: FakeApi(), address: TestPageAddress()));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('account')));
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('settings')), findsOneWidget);
    await tester.binding.handlePopRoute();
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('settings')), findsNothing);
  });

  testWidgets('a reload stays in the player, and back from it is the item\'s page', (tester) async {
    final api = FakeApi();
    final address = TestPageAddress('/item/b/play');
    await tester.pumpWidget(catalogApp(api: api, address: address));
    await tester.pumpAndSettle();
    expect(find.byType(PlayerPage), findsOneWidget);
    await tester.pageBack();
    await tester.pumpAndSettle();
    expect(find.byType(PlayerPage), findsNothing);
    expect(find.byType(ItemPage), findsOneWidget);
    expect(address.route, '/item/b');
  });

  testWidgets('two backs before the browser answered the first leave both pages, and none opens again', (tester) async {
    final address = TestPageAddress();
    await tester.pumpWidget(catalogApp(api: many(), address: address));
    await tester.pumpAndSettle();
    for (final page in const ['/item/i0', '/item/i0/play']) {
      address.type(page);
      await tester.pumpAndSettle();
    }
    expect(find.byType(PlayerPage), findsOneWidget);
    address.holds = true;
    await tester.pageBack();
    await tester.pumpAndSettle();
    await tester.pageBack();
    await tester.pumpAndSettle();
    while (address.waiting > 0) {
      address.answer();
      await tester.pumpAndSettle();
    }
    expect(find.byType(PlayerPage), findsNothing);
    expect(find.byType(ItemPage), findsNothing);
    expect(address.route, '/');
  });

  testWidgets('a reload in the player begins at the person\'s place, and not before it is known', (tester) async {
    const kept = UserState(positionMs: 90000, played: 2, favourite: true);
    final api = FakeApi()..states['b'] = kept;
    var fails = true;
    api.refuse = (call) => call == 'state b' && fails ? const ApiRefusal(503, 'busy') : null;
    await tester.pumpWidget(catalogApp(api: api, address: TestPageAddress('/item/b/play')));
    await tester.pumpAndSettle();
    expect(find.byType(PlayerPage), findsNothing);
    fails = false;
    await tester.tap(find.text(strings.tryAgain));
    await tester.pumpAndSettle();
    expect(tester.widget<PlayerPage>(find.byType(PlayerPage)).item.state, same(kept));
    expect(api.states['b']!.positionMs, 90000);
  });

  testWidgets('an address to nothing, to an item gone or to a library not listed says so, with a way home', (
    tester,
  ) async {
    for (final route in ['/no/such/page', '/item/zz', '/library/nowhere']) {
      final api = FakeApi()..gone.add('zz');
      final address = TestPageAddress(route);
      await tester.pumpWidget(const SizedBox());
      await tester.pumpWidget(catalogApp(api: api, address: address));
      await tester.pumpAndSettle();
      expect(find.text(strings.notHere), findsOneWidget, reason: route);
      await tester.tap(find.byKey(const ValueKey('go-home')));
      await tester.pumpAndSettle();
      expect(find.text(strings.notHere), findsNothing, reason: route);
      expect(Uri.parse(address.route).path, '/', reason: route);
    }
  });

  testWidgets('a library\'s address opens it, under its name', (tester) async {
    await wide(tester);
    final address = TestPageAddress('/library/one');
    final api = SlowLibraries();
    await tester.pumpWidget(catalogApp(api: api, address: address));
    await tester.pump();
    expect(tabTitle(tester), strings.appName, reason: 'the app\'s own name until the library\'s is known');
    api.listed.complete();
    await tester.pumpAndSettle();
    expect(tabTitle(tester), strings.titled('One'));
    expect(find.text(strings.notHere), findsNothing);
  });

  testWidgets('signing out names the tab for the app, not for the page left', (tester) async {
    await wide(tester);
    // What the browser is told the tab is called, as it is told it: the last name sent.
    String? named;
    tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(SystemChannels.platform, (call) async {
      if (call.method == 'SystemChrome.setApplicationSwitcherDescription') {
        named = (call.arguments as Map)['label'] as String?;
      }
      return null;
    });
    addTearDown(() => tester.binding.defaultBinaryMessenger.setMockMethodCallHandler(SystemChannels.platform, null));
    final address = TestPageAddress('/library/one');
    await tester.pumpWidget(catalogApp(api: FakeApi(), address: address));
    await tester.pumpAndSettle();
    expect(named, strings.titled('One'));
    await fromAccountMenu(tester, 'sign-out');
    await tester.pumpAndSettle();
    expect(named, strings.appName);
    expect(address.route, '/', reason: 'who signs in next starts at the home');
  });

  test('a list\'s state is the same whatever order its query comes in', () {
    final one = AppRoute.parse(Uri.parse('/all?view=list&f=a%3A1&hidden=1'));
    final two = AppRoute.parse(Uri.parse('/all?hidden=1&f=a%3A1&view=list'));
    expect(one, two);
    expect((one as SectionRoute).list.picked, ['a:1']);
  });
}
