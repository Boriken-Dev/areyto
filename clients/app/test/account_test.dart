import 'package:areyto_app/api/api.dart';
import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/settings/devices.dart';
import 'package:areyto_app/sign_in.dart';
import 'package:areyto_app/strings.dart';
import 'package:caney/sign_in.dart' show SignInScreen;
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/app.dart';
import 'support/fake_api.dart';

Future<void> sized(WidgetTester tester, Size size) async {
  tester.view.physicalSize = size;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
}

NodeSession signedIn(FakeApi api) =>
    NodeSession(api: api, base: testNode, lasts: const Duration(hours: 1), name: 'ana');

AccountSignIn signIn(String id, String device, Duration used, {bool current = false}) {
  final local = DateTime.now();
  final now = local.toUtc();
  return AccountSignIn(
    id: id,
    device: device,
    made: now.subtract(const Duration(days: 3)),
    used: now.subtract(used),
    usedFrom: '192.0.2.1',
    ends: DateTime(local.year, local.month, local.day + 29, 12).toUtc(),
    current: current,
  );
}

/// The account's three sign-ins: this one, one used an hour ago, one used two days ago, listed in no order.
FakeApi withDevices() => FakeApi()
  ..signInList.addAll([
    signIn('old', 'Firefox on Linux', const Duration(days: 2)),
    signIn('here', 'Chrome on Windows', const Duration(seconds: 5), current: true),
    signIn('recent', 'Safari on iPhone', const Duration(hours: 1)),
  ]);

Future<TestPageAddress> onDevices(WidgetTester tester, FakeApi api) async {
  await sized(tester, const Size(1024, 900));
  final address = TestPageAddress('/settings/devices');
  await tester.pumpWidget(catalogApp(api: api, address: address, session: signedIn(api)));
  await tester.pumpAndSettle();
  return address;
}

void main() {
  for (final (place, size) in [
    ('a phone\'s bar', const Size(390, 844)),
    ('the rail', const Size(700, 900)),
    ('the extended rail', const Size(1200, 900)),
  ]) {
    testWidgets('on $place, one account button opens a menu under the name signed in', (tester) async {
      final semantics = tester.ensureSemantics();
      await sized(tester, size);
      final api = FakeApi();
      await tester.pumpWidget(catalogApp(api: api, session: signedIn(api)));
      await tester.pumpAndSettle();
      expect(
        tester.getSemantics(find.byIcon(Icons.account_circle_outlined)),
        isSemantics(tooltip: strings.account('ana'), isButton: true, hasTapAction: true, isFocusable: true),
        reason: 'a screen reader names the button for the account',
      );
      expect(find.byTooltip(strings.signOut), findsNothing, reason: 'no sign-out icon of its own');

      await tester.tap(find.byKey(const ValueKey('account')));
      await tester.pumpAndSettle();
      expect(find.text(strings.signedInAs('ana')), findsOneWidget);
      expect(find.text(strings.settings), findsOneWidget);
      expect(find.text(strings.signOut), findsOneWidget);
      expect(find.text(strings.signOutEverywhere), findsOneWidget);

      // The name is no entry: tapping it does nothing and leaves the menu open.
      await tester.tap(find.text(strings.signedInAs('ana')), warnIfMissed: false);
      await tester.pumpAndSettle();
      expect(find.text(strings.settings), findsOneWidget);
      expect(api.asked.where((a) => a.startsWith('sign-out')), isEmpty);
      semantics.dispose();
    });
  }

  testWidgets('the menu is reached by keyboard: Enter opens it, Escape closes it, arrows and Enter pick', (
    tester,
  ) async {
    await sized(tester, const Size(1200, 900));
    final api = withDevices();
    final address = TestPageAddress();
    await tester.pumpWidget(catalogApp(api: api, address: address, session: signedIn(api)));
    await tester.pumpAndSettle();
    Focus.of(tester.element(find.byIcon(Icons.account_circle_outlined))).requestFocus();
    await tester.pump();

    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pumpAndSettle();
    expect(find.text(strings.settings), findsOneWidget);
    await tester.sendKeyEvent(LogicalKeyboardKey.escape);
    await tester.pumpAndSettle();
    expect(find.text(strings.settings), findsNothing);

    await tester.sendKeyEvent(LogicalKeyboardKey.space);
    await tester.pumpAndSettle();
    expect(find.text(strings.settings), findsOneWidget);
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowDown);
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await tester.pumpAndSettle();
    expect(address.route, '/settings');
  });

  testWidgets('Signed-in devices is under Settings at its own address, and back is back home', (tester) async {
    await sized(tester, const Size(390, 844));
    final api = withDevices();
    final address = TestPageAddress();
    await tester.pumpWidget(catalogApp(api: api, address: address, session: signedIn(api)));
    await tester.pumpAndSettle();
    await fromAccountMenu(tester, 'settings');
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('settings-devices')));
    await tester.pumpAndSettle();
    expect(find.byType(DevicesSettings), findsOneWidget);
    expect(address.route, '/settings/devices');
    // On a phone the section is over the list of sections: back goes to it, then home.
    address.personBack();
    await tester.pumpAndSettle();
    expect(find.byType(DevicesSettings), findsNothing);
    expect(address.route, '/settings');
    address.personBack();
    await tester.pumpAndSettle();
    expect(address.route, '/');
  });

  testWidgets('Sign out and Sign out everywhere from the menu', (tester) async {
    await sized(tester, const Size(390, 844));
    final api = FakeApi();
    await tester.pumpWidget(catalogApp(api: api, session: signedIn(api)));
    await tester.pumpAndSettle();
    await fromAccountMenu(tester, 'sign-out-everywhere');
    expect(find.byKey(const ValueKey('sign-out-everywhere-sure')), findsOneWidget, reason: 'asked once more');
    await tester.tap(find.text(strings.cancel));
    await tester.pumpAndSettle();
    await fromAccountMenu(tester, 'sign-out');
    expect(api.asked, contains('sign-out'));
    expect(api.asked, isNot(contains('sign-out everywhere')));
    expect(find.byType(SignInScreen), findsOneWidget);
  });

  testWidgets('the devices page lists this device first and marked, the rest latest used first', (tester) async {
    final api = withDevices();
    await onDevices(tester, api);
    double top(String id) => tester.getTopLeft(find.byKey(ValueKey('sign-in:$id'))).dy;
    expect(top('here'), lessThan(top('recent')));
    expect(top('recent'), lessThan(top('old')));
    expect(
      find.descendant(of: find.byKey(const ValueKey('sign-in:here')), matching: find.text(strings.thisDevice)),
      findsOneWidget,
    );
    expect(find.text(strings.thisDevice), findsOneWidget);
    expect(find.textContaining(strings.lastUsed('2 days ago', '192.0.2.1')), findsOneWidget);
    expect(find.textContaining(strings.endsAt('in 29 days')), findsNWidgets(3));
    expect(find.textContaining(strings.signedInBy('password')), findsNWidgets(3));
  });

  testWidgets('ending another device ends its sign-in, with no question, and reads the list again', (tester) async {
    final api = withDevices();
    await onDevices(tester, api);
    await tester.tap(find.byKey(const ValueKey('end:old')));
    await tester.pumpAndSettle();
    expect(find.byType(AlertDialog), findsNothing);
    expect(api.asked, contains('end-sign-in old'));
    expect(api.asked.where((a) => a == 'sign-ins'), hasLength(2));
    expect(find.byKey(const ValueKey('sign-in:old')), findsNothing);
    expect(find.byKey(const ValueKey('sign-in:recent')), findsOneWidget);
    expect(find.byType(SignInScreen), findsNothing);
  });

  testWidgets('Sign out all others asks once, then ends the others alone', (tester) async {
    final api = withDevices();
    await onDevices(tester, api);
    await tester.tap(find.byKey(const ValueKey('sign-out-others')));
    await tester.pumpAndSettle();
    expect(find.text(strings.signOutOthersAsk(2)), findsOneWidget);
    await tester.tap(find.text(strings.cancel));
    await tester.pumpAndSettle();
    expect(api.asked, isNot(contains('sign-out others')));

    await tester.tap(find.byKey(const ValueKey('sign-out-others')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('sign-out-others-sure')));
    await tester.pumpAndSettle();
    expect(api.asked.where((a) => a == 'sign-out others'), hasLength(1));
    expect(find.byKey(const ValueKey('sign-in:here')), findsOneWidget);
    expect(find.byKey(const ValueKey('sign-in:old')), findsNothing);
    expect(find.text(strings.onlyThisDevice), findsOneWidget);
    expect(find.byKey(const ValueKey('sign-out-others')), findsNothing, reason: 'no others left');
    expect(find.byType(SignInScreen), findsNothing);
  });

  testWidgets('ending this device from the list signs out here', (tester) async {
    final api = withDevices();
    await onDevices(tester, api);
    await tester.tap(find.byKey(const ValueKey('end:here')));
    await tester.pumpAndSettle();
    expect(api.asked, contains('sign-out'));
    expect(find.byType(SignInScreen), findsOneWidget);
  });

  testWidgets('a device that cannot be listed says so, with Try again', (tester) async {
    final api = _Failing();
    await onDevices(tester, api);
    expect(find.text(strings.nodeUnreachable), findsOneWidget);
    api.fails = false;
    await tester.tap(find.byKey(const ValueKey('try-again')));
    await tester.pumpAndSettle();
    expect(find.text(strings.noDevices), findsOneWidget);
  });

  group('when, as people say it', () {
    final now = DateTime.utc(2026, 12, 25, 12);
    String when(Duration from) => strings.when(now.add(from), now: now);

    test('moments, minutes and hours', () {
      expect(when(const Duration(seconds: -20)), 'just now');
      expect(when(const Duration(seconds: 20)), 'in a moment');
      expect(when(const Duration(minutes: -1)), '1 minute ago');
      expect(when(const Duration(minutes: -5)), '5 minutes ago');
      expect(when(const Duration(minutes: 5)), 'in 5 minutes');
      expect(when(const Duration(hours: -3)), '3 hours ago');
      expect(when(const Duration(hours: 1)), 'in 1 hour');
    });

    test('days on the calendar, then a date', () {
      expect(when(const Duration(hours: -30)), 'yesterday');
      expect(when(const Duration(hours: 30)), 'tomorrow');
      expect(when(const Duration(days: -3)), '3 days ago');
      expect(when(const Duration(days: 29, hours: 1)), 'in 29 days');
      expect(strings.when(DateTime.utc(2026, 3, 4), now: now), 'on 4 Mar');
      expect(strings.when(DateTime.utc(2025, 3, 4), now: now), 'on 4 Mar 2025');
      expect(strings.when(DateTime.utc(2027, 6, 1), now: now), 'on 1 Jun 2027');
    });

    test('a time given in another zone is said in now\'s', () {
      expect(strings.when(DateTime.utc(2026, 12, 24, 1).toLocal(), now: now), 'yesterday');
    });
  });
}

/// A node that fails to list the sign-ins until told otherwise.
class _Failing extends FakeApi {
  bool fails = true;

  @override
  Future<List<AccountSignIn>> signIns() async {
    if (fails) throw const ApiRefusal(0, 'connection refused');
    return super.signIns();
  }
}
