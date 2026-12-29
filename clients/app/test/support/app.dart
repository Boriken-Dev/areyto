import 'package:areyto_app/api/api.dart';
import 'package:areyto_app/app.dart';
import 'package:areyto_app/layout_store.dart';
import 'package:areyto_app/sign_in.dart';
import 'package:areyto_app/targets/registry.dart';
import 'package:caney/testing.dart';
import 'package:flutter/widgets.dart';
import 'package:flutter_test/flutter_test.dart';

/// Where the test's node is.
final Uri testNode = Uri.parse('http://node.test:8650');

/// A browser's address and history as a test keeps them: its entries, the one shown, back and forward.
class TestAddress implements PageAddress {
  TestAddress([String route = '/']) : _entries = [(route, null)];

  final List<(String, Object?)> _entries;
  int _at = 0;
  final List<VoidCallback> _popped = [];

  /// Every entry's route, the first first.
  List<String> get routes => [for (final e in _entries) e.$1];

  /// Where the entry shown is among [routes].
  int get at => _at;

  @override
  String get route => _entries[_at].$1;

  @override
  Object? get state => _entries[_at].$2;

  @override
  void push(Object? state, String route) {
    _entries.removeRange(_at + 1, _entries.length);
    _entries.add((route, state));
    _at++;
  }

  @override
  void replace(Object? state, String route) => _entries[_at] = (route, state);

  @override
  VoidCallback listen(VoidCallback popped) {
    _popped.add(popped);
    return () => _popped.remove(popped);
  }

  void _show(int at) {
    _at = at;
    for (final p in [..._popped]) {
      p();
    }
  }

  /// The browser's back button.
  void back() => _show(_at - 1);

  /// The browser's forward button.
  void forward() => _show(_at + 1);
}

/// The app signed in to [api] (a sign-in of an hour unless [session] says otherwise), at [address] when given (in
/// memory otherwise), keeping layout choices in [layout].
Widget catalogApp({
  Key? key,
  required AreytoApi api,
  TestAddress? address,
  LayoutStore? layout,
  TargetRegistry? registry,
  NodeSession? session,
}) => AreytoApp(
  key: key,
  session: session ?? NodeSession(api: api, base: testNode, lasts: const Duration(hours: 1)),
  makeApi: (_, _, _) => api,
  routes: addressRouteInformationProvider(address),
  historyBack: address?.back,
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
