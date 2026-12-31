import 'package:areyto_app/routes.dart';
import 'package:areyto_app/strings.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/app.dart';
import 'support/settings_node.dart';

void size(WidgetTester tester, Size size) {
  tester.view.physicalSize = size;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
}

/// Waits for what is being read, the settings part and its forms among it.
Future<void> settle(WidgetTester tester) async {
  for (var i = 0; i < 3; i++) {
    await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 20)));
    await tester.pumpAndSettle();
  }
}

Future<void> press(WidgetTester tester, String key) async {
  final found = find.byKey(ValueKey(key));
  await tester.ensureVisible(found);
  await tester.pumpAndSettle();
  await tester.tap(found);
  await settle(tester);
}

/// The box of the form's field at [path].
Finder field(String path) =>
    find.descendant(of: find.byKey(Key('form-field-$path')), matching: find.byType(TextField), matchRoot: true);

Finder button(String label) => find.widgetWithText(FilledButton, label);

Future<SettingsNodeFake> oneLibrary(WidgetTester tester, {String address = '/settings/libraries/films'}) async {
  final node = SettingsNodeFake();
  node.sources['films'] = {
    'provider': 'shelf',
    'settings': {'root': '/srv/films', 'password': 'open sesame'},
    'values': <Object?>[],
  };
  node.libraries['films'] = {
    'id': 'films',
    'name': 'Films',
    'sources': ['films'],
  };
  await tester.pumpWidget(catalogApp(api: node.api, address: TestPageAddress(address)));
  await settle(tester);
  return node;
}

void main() {
  test('every settings address reads back as that page', () {
    const routes = [
      SettingsRoute(),
      SettingsRoute(SettingsRoute.devices),
      SettingsRoute(SettingsRoute.playback),
      SettingsRoute(SettingsRoute.hidden),
      SettingsRoute(SettingsRoute.libraries),
      SettingsRoute(SettingsRoute.libraries, 'a b/c'),
      SettingsRoute(SettingsRoute.extensions, 'areyto_tiles'),
      SettingsRoute(SettingsRoute.people, 'ana'),
      SettingsRoute(SettingsRoute.server),
    ];
    for (final route in routes) {
      expect(AppRoute.parse(Uri.parse(route.address.toString())), route, reason: '${route.address}');
    }
    expect(const SettingsRoute(SettingsRoute.libraries).address.toString(), '/settings/libraries');
    expect(AppRoute.parse(Uri.parse('/settings/nothing')), isA<UnknownRoute>());
    expect(AppRoute.parse(Uri.parse('/account/devices')), isA<UnknownRoute>());
  });

  testWidgets('a library is added, a folder added to it, scanned and removed', (tester) async {
    size(tester, const Size(1400, 900));
    final node = SettingsNodeFake();
    final address = TestPageAddress();
    await tester.pumpWidget(catalogApp(api: node.api, address: address));
    await settle(tester);
    await fromAccountMenu(tester, 'settings');
    await settle(tester);
    await press(tester, 'settings-libraries');
    expect(find.text(strings.noLibraries), findsOneWidget);

    await press(tester, 'add-library');
    await tester.enterText(find.byKey(const ValueKey('library-name')), 'Home films');
    await tester.enterText(field('root'), '/srv/films');
    await tester.tap(button(strings.add));
    await settle(tester);
    expect(node.libraries['home-films']?['sources'], ['home-films']);
    expect((node.sources['home-films']?['settings'] as Map)['root'], '/srv/films');
    expect(address.route, '/settings/libraries/home-films');

    // The new library is scanned at once, and asked about until the scan ends.
    await tester.pump(const Duration(seconds: 3));
    await settle(tester);
    expect(find.text(strings.scanCounts(3, 0, 0, 0)), findsOneWidget);

    await press(tester, 'add-folder');
    await tester.enterText(field('root'), '/srv/more');
    await tester.tap(button(strings.add));
    await settle(tester);
    await tester.pump(const Duration(seconds: 3));
    await settle(tester);
    expect(node.libraries['home-films']?['sources'], ['home-films', 'home-films-2']);

    await press(tester, 'scan-now');
    await tester.pump(const Duration(seconds: 3));
    await settle(tester);
    expect(node.api.asked.where((a) => a == 'POST /api/v1/libraries/home-films/scans'), hasLength(3));

    await press(tester, 'remove-folder-home-films-2');
    expect(find.text(strings.removeFolderBody), findsOneWidget);
    await tester.tap(button(strings.removeFolder));
    await settle(tester);
    expect(node.sources.keys, ['home-films']);

    await press(tester, 'remove-library');
    expect(find.text(strings.removeLibraryBody(3)), findsOneWidget);
    await tester.tap(button(strings.removeLibrary));
    await settle(tester);
    expect(node.libraries, isEmpty);
    expect(node.sources, isEmpty);
    expect(address.route, '/settings/libraries');
  });

  testWidgets('items whose files are gone are named after a scan and cleared', (tester) async {
    size(tester, const Size(1400, 1400));
    final node = SettingsNodeFake();
    node.libraries['films'] = {'id': 'films', 'name': 'Films', 'sources': <Object?>[]};
    await tester.pumpWidget(
      catalogApp(
        api: node.api,
        address: TestPageAddress(const SettingsRoute(SettingsRoute.libraries, 'films').address.toString()),
      ),
    );
    await settle(tester);
    expect(find.text(strings.missingFiles), findsNothing);

    node.missing['films'] = [for (var i = 0; i < 7; i++) 'gone-$i.film'];
    await press(tester, 'scan-now');
    await tester.pump(const Duration(seconds: 3));
    await settle(tester);
    expect(find.text(strings.missingFilesSay(7)), findsOneWidget);
    expect(find.text('gone-4.film'), findsOneWidget);
    expect(find.text('gone-5.film'), findsNothing);
    expect(find.text(strings.andMore(2)), findsOneWidget);

    await press(tester, 'clear-missing');
    expect(find.text(strings.clearMissingAsk(7)), findsOneWidget);
    await tester.tap(find.widgetWithText(FilledButton, strings.clearMissing));
    await settle(tester);
    expect(node.api.asked, contains('DELETE /api/v1/libraries/films/missing'));
    expect(find.text(strings.missingFiles), findsNothing);
  });

  testWidgets('a folder the server refuses is said at its field', (tester) async {
    size(tester, const Size(1400, 900));
    final node = await oneLibrary(tester);
    await press(tester, 'add-folder');
    await tester.enterText(field('root'), '/nowhere');
    await tester.tap(button(strings.add));
    await settle(tester);
    final box = tester.widget<TextField>(field('root'));
    expect(box.decoration?.errorText, contains('there is no such folder'));
    expect(node.libraries['films']?['sources'], ['films']);
  });

  testWidgets('a secret left alone stays as it was, and is never shown', (tester) async {
    size(tester, const Size(1400, 900));
    final node = await oneLibrary(tester);
    await press(tester, 'change-folder-films');
    expect(find.textContaining('open sesame'), findsNothing);
    expect(find.text(redacted), findsNothing);
    await tester.enterText(field('root'), '/srv/movies');
    await tester.tap(button(strings.save).last);
    await settle(tester);
    expect((node.put.last['settings'] as Map)['password'], redacted);
    expect((node.sources['films']?['settings'] as Map)['password'], 'open sesame');
    expect((node.sources['films']?['settings'] as Map)['root'], '/srv/movies');
  });

  testWidgets('an extension says why it is off, and its own form turns it on', (tester) async {
    size(tester, const Size(1400, 900));
    final node = SettingsNodeFake();
    final address = TestPageAddress('/settings/extensions');
    await tester.pumpWidget(catalogApp(api: node.api, address: address));
    await settle(tester);
    await press(tester, 'extension-mapper');
    expect(address.route, '/settings/extensions/mapper');
    expect(find.text('set `enabled` to use it'), findsOneWidget);

    await tester.enterText(field('address'), 'nowhere');
    await tester.tap(button(strings.save));
    await settle(tester);
    expect(tester.widget<TextField>(field('address')).decoration?.errorText, contains('this is no address'));

    await tester.enterText(field('address'), 'maps.example');
    await tester.tap(find.byType(Switch));
    await tester.pumpAndSettle();
    await tester.tap(button(strings.save));
    await settle(tester);
    expect(node.mapper, {'enabled': true, 'address': 'maps.example'});
    expect(find.text('set `enabled` to use it'), findsNothing);
    expect(tester.widget<Text>(find.byKey(const ValueKey('extension-state'))).data, strings.turnedOn);
  });

  testWidgets('a person is added, signs in, is turned off and is refused', (tester) async {
    size(tester, const Size(1400, 900));
    final node = SettingsNodeFake();
    final address = TestPageAddress('/settings/people');
    await tester.pumpWidget(catalogApp(api: node.api, address: address));
    await settle(tester);

    await press(tester, 'add-account');
    await tester.enterText(find.byKey(const ValueKey('account-name')), 'ana');
    await tester.enterText(find.byKey(const ValueKey('account-password')), 'a secret phrase');
    await press(tester, 'account-add');
    final name = tester.widget<TextField>(find.byKey(const ValueKey('account-name')));
    expect(name.decoration?.errorText, contains('is taken'));

    await tester.enterText(find.byKey(const ValueKey('account-name')), 'bo');
    await tester.enterText(find.byKey(const ValueKey('account-groups')), 'family, guests');
    await press(tester, 'account-add');
    expect(address.route, '/settings/people/bo');
    expect(node.accounts['bo']?['groups'], ['family', 'guests']);
    expect(node.signsIn('bo', 'a secret phrase'), isTrue);

    await press(tester, 'toggle-account');
    expect(node.signsIn('bo', 'a secret phrase'), isFalse);
    expect(find.text(strings.accountOff), findsOneWidget);
    await press(tester, 'toggle-account');
    expect(node.signsIn('bo', 'a secret phrase'), isTrue);

    await press(tester, 'remove-account');
    await tester.tap(button(strings.removeAccount));
    await settle(tester);
    expect(node.accounts.keys, ['ana']);
  });

  testWidgets('the last way to manage is kept, and the server says so', (tester) async {
    size(tester, const Size(1400, 900));
    final node = SettingsNodeFake();
    await tester.pumpWidget(catalogApp(api: node.api, address: TestPageAddress('/settings/people/ana')));
    await settle(tester);
    await press(tester, 'toggle-account');
    expect(find.textContaining('last way'), findsOneWidget);
    expect(node.signsIn('ana', 'first password'), isTrue);
  });

  testWidgets('rights set in the configuration file are shown and not changed here', (tester) async {
    size(tester, const Size(1400, 900));
    final node = SettingsNodeFake()..configured = true;
    await tester.pumpWidget(catalogApp(api: node.api, address: TestPageAddress('/settings/people')));
    await settle(tester);
    expect(find.text(strings.rightsInFile), findsOneWidget);
    expect(find.text(strings.subject('group:admin')), findsOneWidget);
    expect(find.byKey(const ValueKey('add-grant')), findsNothing);
    expect(find.byKey(const ValueKey('change-grant-group:admin')), findsNothing);
    expect(find.byKey(const ValueKey('remove-grant-group:admin')), findsNothing);
  });

  testWidgets('the server page says how it stands and tries a failed task again', (tester) async {
    size(tester, const Size(1400, 2400));
    final node = SettingsNodeFake();
    await tester.pumpWidget(catalogApp(api: node.api, address: TestPageAddress('/settings/server')));
    await settle(tester);
    expect(find.text('1.2.3'), findsOneWidget);
    expect(find.textContaining('the file could not be read'), findsOneWidget);
    expect(find.text(strings.changeInFile('/etc/areyto/areyto.cfg')), findsOneWidget);
    final says = tester.widget<SelectableText>(find.byKey(const ValueKey('config-says'))).data;
    expect(says, 'server.listen = 0.0.0.0:8650\ndatabase.location = $redacted');

    await press(tester, 'retry-7');
    expect(node.failed, isEmpty);
    expect(find.textContaining('the file could not be read'), findsNothing);
  });

  testWidgets('a person without manage has Settings with their own sections and no server section', (tester) async {
    size(tester, const Size(1400, 900));
    final node = SettingsNodeFake(rights: const ['list', 'view']);
    final address = TestPageAddress();
    await tester.pumpWidget(catalogApp(api: node.api, address: address));
    await settle(tester);
    await fromAccountMenu(tester, 'settings');
    await settle(tester);
    expect(address.route, '/settings');
    for (final id in SettingsRoute.own) {
      expect(find.byKey(ValueKey('settings-$id')), findsOneWidget);
    }
    expect(find.text(strings.thisServer), findsNothing);
    for (final id in SettingsRoute.ofServer) {
      expect(find.byKey(ValueKey('settings-$id')), findsNothing);
    }
    await press(tester, 'settings-devices');
    expect(address.route, '/settings/devices');
    expect(node.api.asked, contains('sign-ins'));
  });

  testWidgets('a server address says why to a person without manage', (tester) async {
    final node = SettingsNodeFake(rights: const ['list', 'view']);
    await tester.pumpWidget(catalogApp(api: node.api, address: TestPageAddress('/settings/libraries')));
    await settle(tester);
    expect(find.text(strings.onlyManagers), findsOneWidget);
    expect(node.api.asked.where((a) => a.contains('/api/v1/')), isEmpty);
  });

  testWidgets('with manage the server\'s sections come after the person\'s own, under their own heading', (
    tester,
  ) async {
    size(tester, const Size(1400, 900));
    final node = SettingsNodeFake();
    await tester.pumpWidget(catalogApp(api: node.api, address: TestPageAddress('/settings')));
    await settle(tester);
    double top(Finder found) => tester.getTopLeft(found).dy;
    final heading = find.text(strings.thisServer);
    for (final id in SettingsRoute.own) {
      expect(top(find.byKey(ValueKey('settings-$id'))), lessThan(top(heading)));
    }
    for (final id in SettingsRoute.ofServer) {
      expect(top(find.byKey(ValueKey('settings-$id'))), greaterThan(top(heading)));
    }
  });

  testWidgets('a narrow window shows the list, then the page chosen', (tester) async {
    size(tester, const Size(420, 800));
    final address = TestPageAddress('/settings');
    final node = SettingsNodeFake();
    node.libraries['films'] = {'id': 'films', 'name': 'Films', 'sources': <Object?>[]};
    await tester.pumpWidget(catalogApp(api: node.api, address: address));
    await settle(tester);
    expect(find.text(strings.chooseSection), findsNothing);
    expect(find.byKey(const ValueKey('settings-libraries')).hitTestable(), findsOneWidget);

    await press(tester, 'settings-libraries');
    expect(find.byKey(const ValueKey('settings-libraries')).hitTestable(), findsNothing);
    await press(tester, 'library-films');
    expect(address.route, '/settings/libraries/films');
    expect(find.byKey(const ValueKey('library-films')).hitTestable(), findsNothing);
    expect(find.byKey(const ValueKey('library-page')), findsOneWidget);

    await tester.tap(find.byType(BackButton));
    await settle(tester);
    expect(address.route, '/settings/libraries');
    expect(find.byKey(const ValueKey('library-films')).hitTestable(), findsOneWidget);
  });
}
