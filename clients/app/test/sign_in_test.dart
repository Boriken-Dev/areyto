import 'dart:async';
import 'dart:io';

import 'package:areyto_app/api/api.dart';
import 'package:areyto_app/api/http_api.dart';
import 'package:areyto_app/api/wire.dart';
import 'package:areyto_app/layout_store.dart';
import 'package:areyto_app/sections/item.dart';
import 'package:caney/testing.dart' show addressRouteInformationProvider;
import 'package:http/http.dart' as http;
import 'package:http/testing.dart';
import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/app.dart';
import 'package:areyto_app/sign_in.dart';
import 'package:areyto_app/strings.dart';
import 'package:caney/sign_in.dart' hide SignInAnswer;
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/app.dart';
import 'support/fake_api.dart';

http.Response wire(Object? value, {int status = 200}) =>
    http.Response.bytes(dartToWire(value), status, headers: {'content-type': wireMediaType});

final Uri node = Uri.parse('http://node.test:8650');

/// A node's sign-in as the screen reaches it: what it was asked, and the answer or refusal it gives.
class FakeDoor {
  FakeDoor({
    this.answer = const SignInAnswer(token: 'tok', seconds: 3600, name: 'ana'),
    this.refusal,
    this.refusesCookie = false,
  });

  final SignInAnswer answer;
  final ApiRefusal? refusal;

  /// Whether the node sets no cookie, as one with no public URL of its own: 403 `foreign_origin`.
  final bool refusesCookie;
  final List<(String, String)> passwords = [];
  final List<String?> tokens = [];
  final List<bool> cookies = [];
  final FakeApi api = FakeApi();

  Future<SignInAnswer> signIn(Uri base, String name, String password, {bool cookie = false}) async {
    passwords.add((name, password));
    cookies.add(cookie);
    if (refusal != null) throw refusal!;
    if (cookie && refusesCookie) throw const ApiRefusal(403, 'not this page', code: 'foreign_origin');
    return answer;
  }

  AreytoApi makeApi(Uri base, String? token, void Function() onUnauthorized) {
    tokens.add(token);
    return api;
  }
}

Future<void> fill(WidgetTester tester, String account, String secret) async {
  await tester.enterText(find.byKey(const ValueKey('sign-in-account')), account);
  await tester.enterText(find.byKey(const ValueKey('sign-in-secret-password')), secret);
  await tester.pump();
  await tester.tap(find.byKey(const ValueKey('sign-in-submit')));
  await tester.pump();
  await tester.pump();
}

Widget screen(FakeDoor door, ValueChanged<NodeSession> onSignedIn, {bool cookie = false}) => MaterialApp(
  home: NodeSignIn(node: node, signIn: door.signIn, makeApi: door.makeApi, onSignedIn: onSignedIn, cookie: cookie),
);

/// The app opening at [route], asking [resume] who the browser is signed in as.
Widget opening(FakeDoor door, SessionResume resume, {String route = '/'}) => AreytoApp(
  node: node,
  resume: resume,
  signIn: door.signIn,
  makeApi: door.makeApi,
  routes: addressRouteInformationProvider(TestAddress(route)),
  layout: MemoryLayoutStore(),
);

void main() {
  testWidgets('a password signs in for a token, which the client sends as its bearer', (tester) async {
    final door = FakeDoor();
    NodeSession? session;
    await tester.pumpWidget(screen(door, (s) => session = s));
    await fill(tester, 'ana', 'secret');

    expect(door.passwords, [('ana', 'secret')]);
    expect(door.tokens, ['tok']);
    expect(session, isNotNull);
    expect(session!.lasts, const Duration(hours: 1));
    expect(session!.signedIn, isTrue);
    expect(session!.name, 'ana');
  });

  testWidgets('a refused password says so and signs nobody in', (tester) async {
    final door = FakeDoor(refusal: const ApiRefusal(401, 'unauthorized', code: 'unauthorized'));
    NodeSession? session;
    await tester.pumpWidget(screen(door, (s) => session = s));
    await fill(tester, 'ana', 'wrong');

    expect(find.text(strings.passwordRefused), findsOneWidget);
    expect(door.tokens, isEmpty);
    expect(session, isNull);
  });

  testWidgets('a node that fails otherwise shows the screen\'s failure', (tester) async {
    final door = FakeDoor(refusal: const ApiRefusal(0, 'connection refused'));
    NodeSession? session;
    await tester.pumpWidget(screen(door, (s) => session = s));
    await fill(tester, 'ana', 'secret');

    expect(find.text(const SignInStrings().failed), findsOneWidget);
    expect(session, isNull);
  });

  testWidgets('a key in the password field is the bearer as it is, with no sign-in to lapse', (tester) async {
    final door = FakeDoor();
    NodeSession? session;
    await tester.pumpWidget(screen(door, (s) => session = s));
    await fill(tester, 'anyone', 'ck_abc');

    expect(door.passwords, isEmpty, reason: 'a key is not sent as a password');
    expect(door.tokens, ['ck_abc']);
    expect(door.api.asked, contains('libraries'), reason: 'the key is checked against the node');
    expect(session!.signedIn, isFalse);
  });

  testWidgets('a sign-in that lapses, the node saying so, asks for sign-in again, at the same node', (tester) async {
    final api = FakeApi()..accountAnswer = null;
    await tester.pumpWidget(
      AreytoApp(
        session: NodeSession(api: api, base: node, lasts: const Duration(seconds: 5)),
      ),
    );
    await tester.pump();
    expect(find.byType(SignInScreen), findsNothing);

    await tester.pump(const Duration(seconds: 4));
    expect(find.byType(SignInScreen), findsNothing);
    await tester.pump(const Duration(seconds: 2));
    await tester.pump();
    expect(find.byType(SignInScreen), findsOneWidget);
    expect(find.text(strings.signInLapsed), findsOneWidget);
  });

  testWidgets('when the app\'s count runs out the node is asked: still signed in counts again, a 401 signs out', (
    tester,
  ) async {
    final api = FakeApi()..accountAnswer = const AccountInfo(name: 'ana', seconds: 60);
    await tester.pumpWidget(
      AreytoApp(
        session: NodeSession(api: api, base: node, lasts: const Duration(seconds: 5)),
      ),
    );
    await tester.pump();
    await tester.pump(const Duration(seconds: 6));
    await tester.pump();
    expect(api.asked.where((a) => a == 'account'), hasLength(1));
    expect(find.byType(SignInScreen), findsNothing, reason: 'another tab kept the sign-in going');

    // Signed out elsewhere meanwhile: the node's 60 seconds are counted before it is asked again.
    api.accountAnswer = null;
    await tester.pump(const Duration(seconds: 50));
    expect(api.asked.where((a) => a == 'account'), hasLength(1));
    expect(find.byType(SignInScreen), findsNothing);
    await tester.pump(const Duration(seconds: 11));
    await tester.pump();
    expect(api.asked.where((a) => a == 'account'), hasLength(2));
    expect(find.byType(SignInScreen), findsOneWidget);
    expect(find.text(strings.signInLapsed), findsOneWidget);
  });

  testWidgets('a page left open when the sign-in ends is read again as who signs in next', (tester) async {
    final door = FakeDoor();
    final first = FakeApi(items: [fakeItem('a', 'tall')]), next = FakeApi(items: [fakeItem('a', 'tall')]);
    first.accountAnswer = null;
    await tester.pumpWidget(
      AreytoApp(
        session: NodeSession(api: first, base: node, lasts: const Duration(seconds: 5)),
        signIn: door.signIn,
        makeApi: (_, _, _) => next,
        routes: addressRouteInformationProvider(TestAddress('/item/a')),
        layout: MemoryLayoutStore(),
      ),
    );
    await tester.pump();
    await tester.pump();
    expect(find.byType(ItemPage), findsOneWidget);
    await tester.pump(const Duration(seconds: 6));
    await tester.pump();
    await fill(tester, 'ben', 'secret');
    await tester.pumpAndSettle();
    expect(find.byType(ItemPage), findsOneWidget, reason: 'the page asked for stays');
    expect(tester.widget<ItemPage>(find.byType(ItemPage)).api, next);
    expect(
      next.asked.where((a) => a == 'item a').length,
      greaterThanOrEqualTo(2),
      reason: 'by the address, then the page',
    );
  });

  testWidgets('a node that stops taking the token asks for sign-in again', (tester) async {
    final door = FakeDoor();
    late void Function() refused;
    await tester.pumpWidget(
      AreytoApp(
        signIn: door.signIn,
        makeApi: (base, token, onUnauthorized) {
          refused = onUnauthorized;
          return door.makeApi(base, token, onUnauthorized);
        },
        session: null,
      ),
    );
    await tester.enterText(find.byType(TextField), 'node.test:8650');
    await tester.tap(find.text(strings.connect));
    await tester.pump();
    await fill(tester, 'ana', 'secret');
    await tester.pump();
    expect(find.byType(SignInScreen), findsNothing);

    refused();
    await tester.pump();
    expect(find.byType(SignInScreen), findsOneWidget);
    expect(find.text(strings.signInLapsed), findsOneWidget);
  });

  testWidgets('signing out ends a sign-in on the node; a key is only forgotten', (tester) async {
    final api = FakeApi();
    await tester.pumpWidget(
      AreytoApp(
        session: NodeSession(api: api, base: node, lasts: const Duration(hours: 1)),
      ),
    );
    await tester.pump();
    await fromAccountMenu(tester, 'sign-out');
    await tester.pump();
    expect(api.asked, contains('sign-out'));
    expect(find.byType(SignInScreen), findsOneWidget);

    final keyed = FakeApi();
    await tester.pumpWidget(const SizedBox());
    await tester.pumpWidget(
      AreytoApp(
        session: NodeSession(api: keyed, base: node),
      ),
    );
    await tester.pump();
    await fromAccountMenu(tester, 'sign-out');
    await tester.pump();
    expect(keyed.asked, isNot(contains('sign-out')));
    expect(find.byType(SignInScreen), findsOneWidget);
  });

  testWidgets('where the browser keeps the sign-in, a password signs in for its cookie and the app keeps no token', (
    tester,
  ) async {
    final door = FakeDoor();
    NodeSession? session;
    await tester.pumpWidget(screen(door, (s) => session = s, cookie: true));
    await fill(tester, 'ana', 'secret');

    expect(door.cookies, [true]);
    expect(door.tokens, [null], reason: 'the client sends no bearer: the browser sends its cookie');
    expect(session!.signedIn, isTrue);
    expect(session!.lasts, const Duration(hours: 1));
  });

  testWidgets('a node that sets no cookie (no public URL) keeps the sign-in a bearer in memory', (tester) async {
    final door = FakeDoor(refusesCookie: true);
    NodeSession? session;
    await tester.pumpWidget(screen(door, (s) => session = s, cookie: true));
    await fill(tester, 'ana', 'secret');

    expect(door.cookies, [true, false]);
    expect(door.tokens, ['tok']);
    expect(session!.signedIn, isTrue);
  });

  testWidgets('a key stays a bearer in memory where the browser keeps sign-ins', (tester) async {
    final door = FakeDoor();
    await tester.pumpWidget(screen(door, (_) {}, cookie: true));
    await fill(tester, 'anyone', 'ck_abc');
    expect(door.passwords, isEmpty);
    expect(door.tokens, ['ck_abc']);
  });

  testWidgets('signed in already, the page asked for opens straight, with no sign-in screen at any frame', (
    tester,
  ) async {
    final door = FakeDoor();
    final answer = Completer<NodeSession?>();
    await tester.pumpWidget(opening(door, (base, _, _) => answer.future, route: '/item/abc'));
    for (var i = 0; i < 5; i++) {
      await tester.pump(const Duration(milliseconds: 100));
      expect(find.byType(SignInScreen), findsNothing);
      expect(find.byType(TextField), findsNothing, reason: 'nothing to type in while the node is asked');
      expect(find.text(strings.nodeUnreachable), findsNothing);
      expect(find.byType(ItemPage), findsNothing);
    }
    answer.complete(NodeSession(api: door.api, base: node, lasts: const Duration(hours: 1)));
    await tester.pump();
    expect(find.byType(SignInScreen), findsNothing);
    await tester.pumpAndSettle();
    expect(find.byType(ItemPage), findsOneWidget);
    expect(door.api.asked, contains('item abc'));
  });

  testWidgets('signed in by nobody, the sign-in screen, then the page that was asked for', (tester) async {
    final door = FakeDoor();
    await tester.pumpWidget(opening(door, (base, _, _) async => null, route: '/item/abc'));
    await tester.pumpAndSettle();
    expect(find.byType(SignInScreen), findsOneWidget);
    expect(find.text(strings.signInLapsed), findsNothing, reason: 'nobody lapsed');
    await fill(tester, 'ana', 'secret');
    await tester.pumpAndSettle();
    expect(find.byType(ItemPage), findsOneWidget);
    expect(door.api.asked, contains('item abc'));
  });

  testWidgets('a node that cannot be reached says so and asks again; it is not signed out', (tester) async {
    final door = FakeDoor();
    var asked = 0;
    await tester.pumpWidget(
      opening(door, (base, _, _) async {
        if (asked++ == 0) throw const ApiRefusal(0, 'connection refused');
        return NodeSession(api: door.api, base: node, lasts: const Duration(hours: 1));
      }),
    );
    await tester.pumpAndSettle();
    expect(find.text(strings.nodeUnreachable), findsOneWidget);
    expect(find.byType(SignInScreen), findsNothing);
    await tester.tap(find.byKey(const ValueKey('try-again')));
    await tester.pumpAndSettle();
    expect(asked, 2);
    expect(find.text(strings.nodeUnreachable), findsNothing);
    expect(find.byType(SignInScreen), findsNothing);
    expect(find.byKey(const ValueKey('search')), findsOneWidget, reason: 'the catalog');
  });

  testWidgets('the lapse timer counts the seconds the browser\'s sign-in has left', (tester) async {
    final door = FakeDoor();
    door.api.accountAnswer = null;
    await tester.pumpWidget(
      opening(door, (base, _, _) async => NodeSession(api: door.api, base: node, lasts: const Duration(seconds: 5))),
    );
    await tester.pump();
    await tester.pump();
    expect(find.byType(SignInScreen), findsNothing);
    await tester.pump(const Duration(seconds: 6));
    await tester.pump();
    expect(find.byType(SignInScreen), findsOneWidget);
    expect(find.text(strings.signInLapsed), findsOneWidget);
  });

  test('the browser\'s sign-in is asked of the account route: someone, nobody, or a node out of reach', () async {
    http.Response Function(http.Request) answer = (_) => wire({
      'name': 'ana',
      'rights': ['view'],
      'by': 'password',
      'seconds': 120,
    });
    var told = 0;
    final tokens = <String?>[];
    AreytoApi make(Uri base, String? token, void Function() refused) {
      tokens.add(token);
      return HttpAreytoApi(
        base: base,
        token: token,
        onUnauthorized: refused,
        client: MockClient((r) async => answer(r)),
      );
    }

    final session = await resumeByCookie(node, make, () => told++);
    expect(tokens, [null]);
    expect((session!.lasts, session.name, session.signedIn), (const Duration(seconds: 120), 'ana', true));

    answer = (_) => wire({'error': 'no', 'code': 'unauthorized'}, status: 401);
    expect(await resumeByCookie(node, make, () => told++), isNull);
    expect(told, 0, reason: 'nobody signed in is no sign-in that ended');

    answer = (_) => throw const SocketException('refused');
    await expectLater(resumeByCookie(node, make, () => told++), throwsA(isA<ApiRefusal>()));
  });

  testWidgets('signing out everywhere is asked once more, then ends every sign-in and this one', (tester) async {
    final api = FakeApi();
    await tester.pumpWidget(catalogApp(api: api));
    await tester.pumpAndSettle();
    await fromAccountMenu(tester, 'sign-out-everywhere');
    await tester.pumpAndSettle();
    await tester.tap(find.text(strings.cancel));
    await tester.pumpAndSettle();
    expect(api.asked.where((a) => a.startsWith('sign-out')), isEmpty);
    expect(find.byType(SignInScreen), findsNothing);

    await fromAccountMenu(tester, 'sign-out-everywhere');
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('sign-out-everywhere-sure')));
    await tester.pumpAndSettle();
    expect(api.asked, contains('sign-out everywhere'));
    expect(api.asked, isNot(contains('sign-out')));
    expect(find.byType(SignInScreen), findsOneWidget);
  });
}
