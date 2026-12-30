import 'package:areyto_app/api/api.dart';
import 'package:areyto_app/app.dart';
import 'package:areyto_app/layout_store.dart';
import 'package:areyto_app/sign_in.dart';
import 'package:areyto_app/targets/registry.dart';
import 'package:caney/testing.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

export 'package:caney/testing.dart' show TestPageAddress;

/// Where the test's node is.
final Uri testNode = Uri.parse('http://node.test:8650');

/// The app signed in to [api] (a sign-in of an hour unless [session] says otherwise), at [address] when given (in
/// memory otherwise), keeping layout choices in [layout].
Widget catalogApp({
  Key? key,
  required AreytoApi api,
  TestPageAddress? address,
  LayoutStore? layout,
  TargetRegistry? registry,
  NodeSession? session,
}) => AreytoApp(
  key: key,
  session: session ?? NodeSession(api: api, base: testNode, lasts: const Duration(hours: 1)),
  makeApi: (_, _, _) => api,
  routes: addressRouteInformationProvider(address),
  historyBack: address?.personBack,
  layout: layout ?? MemoryLayoutStore(),
  registry: registry ?? TargetRegistry.standard(),
);

/// Opens the account's menu and picks the entry keyed [entry] (`devices`, `sign-out`, `sign-out-everywhere`).
Future<void> fromAccountMenu(WidgetTester tester, String entry) async {
  await tester.tap(find.byKey(const ValueKey('account')));
  await tester.pumpAndSettle();
  await tester.tap(find.byKey(ValueKey(entry)));
  await tester.pumpAndSettle();
}
