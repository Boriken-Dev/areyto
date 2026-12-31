import 'package:areyto_app/api/api.dart';
import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/settings/hidden.dart' show hiddenQuery;
import 'package:areyto_app/strings.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/app.dart';
import 'support/fake_api.dart';

const String certificate = 'sha256:aaaa';

/// A node that knows ana: the password `first password`, and one certificate where [takes].
class Account {
  Account({String kind = 'password', this.takes = false, List<String> may = const ["Open an item's page"]}) {
    api = FakeApi()
      ..accountAnswer = AccountInfo(
        name: 'ana',
        kind: kind,
        groups: const ['family'],
        may: may,
        rights: const ['view'],
        by: kind == 'key' ? 'key' : 'password',
        seconds: kind == 'key' ? null : 3600,
      )
      ..routes = _answer;
  }

  final bool takes;
  late final FakeApi api;
  String password = 'first password';
  final List<String> certificates = [certificate];

  Future<Object?> _answer(String method, String path, Object? body) async {
    switch ((method, path)) {
      case ('GET', '/api/v1/account/certificates'):
        return {
          'taken': takes,
          'certificates': [
            if (takes)
              for (final fingerprint in certificates) {'fingerprint': fingerprint, 'presented': false},
          ],
        };
      case ('DELETE', '/api/v1/account/certificates/sha256%3Aaaaa'):
        certificates.remove(certificate);
        return null;
      case ('PUT', '/api/v1/account/password'):
        final said = body! as Map<Object?, Object?>;
        if (said['password'] != password) {
          throw const ApiRefusal(400, '`password`: that is not your password', code: 'bad_request');
        }
        password = '${said['new_password']}';
        return null;
      default:
        throw ApiRefusal(404, 'no such route: $method $path', code: 'not_found');
    }
  }
}

Future<void> onYou(WidgetTester tester, Account account) async {
  tester.view.physicalSize = const Size(1200, 1400);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(catalogApp(api: account.api, address: TestPageAddress('/settings/you')));
  await tester.pumpAndSettle();
}

Future<void> press(WidgetTester tester, String key) async {
  await tester.ensureVisible(find.byKey(ValueKey(key)));
  await tester.pumpAndSettle();
  await tester.tap(find.byKey(ValueKey(key)));
  await tester.pumpAndSettle();
}

TextField field(WidgetTester tester, String key) => tester.widget<TextField>(find.byKey(ValueKey(key)));

void main() {
  testWidgets('You says the name, the groups and what the account may do', (tester) async {
    await onYou(tester, Account());
    final page = find.byKey(const ValueKey('you-page'));
    for (final words in ['ana', 'family', "Open an item's page", strings.accountKind('password')]) {
      expect(
        find.descendant(of: page, matching: find.text(words)),
        findsOneWidget,
        reason: words,
      );
    }
    expect(find.text(strings.certificates), findsNothing, reason: 'the node takes none');
  });

  testWidgets('a password is changed, the wrong present one refused at its field', (tester) async {
    final account = Account();
    await onYou(tester, account);
    await press(tester, 'change-password');
    await tester.enterText(find.byKey(const ValueKey('present-password')), 'not it');
    await tester.enterText(find.byKey(const ValueKey('next-password')), 'second password');
    await press(tester, 'password-save');
    expect(field(tester, 'present-password').decoration?.errorText, 'that is not your password');
    expect(field(tester, 'next-password').decoration?.errorText, isNull);
    expect(account.password, 'first password');

    await tester.enterText(find.byKey(const ValueKey('present-password')), 'first password');
    await press(tester, 'password-save');
    expect(account.password, 'second password');
    expect(find.byKey(const ValueKey('present-password')), findsNothing);
    expect(find.text(strings.yourPasswordChanged), findsOneWidget);
  });

  testWidgets('a key account makes a new key, shown once', (tester) async {
    final account = Account(kind: 'key');
    await onYou(tester, account);
    expect(find.byKey(const ValueKey('change-password')), findsNothing);
    await press(tester, 'replace-key');
    expect(account.api.asked, isNot(contains('new-key')), reason: 'asked first: the old one stops');
    await tester.tap(find.widgetWithText(FilledButton, strings.newKey));
    await tester.pumpAndSettle();
    expect(find.text(account.api.nextKey), findsOneWidget);
    await press(tester, 'key-done');
    expect(find.text(account.api.nextKey), findsNothing);
  });

  testWidgets('a directory account says where its password is changed', (tester) async {
    await onYou(tester, Account(kind: 'directory'));
    expect(find.text(strings.passwordInDirectory), findsOneWidget);
    expect(find.byKey(const ValueKey('change-password')), findsNothing);
    expect(find.byKey(const ValueKey('replace-key')), findsNothing);
  });

  testWidgets('a certificate is listed where the node takes them, and removed', (tester) async {
    final account = Account(takes: true);
    await onYou(tester, account);
    expect(find.text(certificate), findsOneWidget);
    await press(tester, 'remove-certificate-$certificate');
    await tester.tap(find.widgetWithText(FilledButton, strings.removeCertificate));
    await tester.pumpAndSettle();
    expect(account.certificates, isEmpty);
    expect(find.text(certificate), findsNothing);
    expect(find.text(strings.noCertificates), findsOneWidget);
  });

  testWidgets('a hidden item is shown again, and the list it was out of has it', (tester) async {
    tester.view.physicalSize = const Size(1400, 900);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final shelf = fakeItem('shelf', 'even', title: 'Shelf');
    final under = fakeItem('under', 'even', title: 'Under it');
    final kept = fakeItem('kept', 'even', title: 'Kept');
    final api = FakeApi(items: [kept, shelf])..states['shelf'] = const UserState(hidden: true);
    // As the node does: what a person hid and what is under it is theirs alone to ask for.
    api.itemsOf = (query) =>
        query == hiddenQuery ? [shelf, under] : [kept, if (!(api.states['shelf']?.hidden ?? false)) shelf];
    final address = TestPageAddress('/all');
    await tester.pumpWidget(catalogApp(api: api, address: address));
    await tester.pumpAndSettle();
    expect(find.text('Shelf'), findsNothing);

    await fromAccountMenu(tester, 'settings');
    await press(tester, 'settings-hidden');
    expect(address.route, '/settings/hidden');
    expect(find.text('Shelf'), findsOneWidget);
    expect(find.text('Under it'), findsNothing, reason: 'it comes back with what was hidden');

    await press(tester, 'show:shelf');
    expect(api.written.map((w) => (w.$1, w.$2.hidden)), [('shelf', false)]);
    expect(find.text(strings.nothingHidden), findsOneWidget);

    while (address.route != '/all') {
      await tester.binding.handlePopRoute();
      await tester.pumpAndSettle();
    }
    expect(find.text('Shelf'), findsOneWidget);
  });
}
