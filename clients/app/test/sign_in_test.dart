import 'dart:async';
import 'dart:io';

import 'package:areyto_app/api/api.dart';
import 'package:areyto_app/api/http_api.dart';
import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/api/wire.dart';
import 'package:areyto_app/app.dart';
import 'package:areyto_app/layout_store.dart';
import 'package:areyto_app/sections/item.dart';
import 'package:areyto_app/sign_in.dart';
import 'package:areyto_app/strings.dart';
import 'package:caney/sign_in.dart' hide SignInAnswer;
import 'package:caney/testing.dart' show addressRouteInformationProvider;
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:http/testing.dart';
import 'package:material_ui/material_ui.dart';

import 'support/app.dart';
import 'support/fake_api.dart';

http.Response wire(Object? value, {int status = 200}) =>
    http.Response.bytes(dartToWire(value), status, headers: {'content-type': wireMediaType});

final Uri node = Uri.parse('http://node.test:8650');

/// A node's sign-in as the screen reaches it: what it was asked, and the answer or refusal it gives.
class FakeDoor extends FakeApi {
  FakeDoor({
    super.items,
    this.answer = const SignInAnswer(token: 'tok', seconds: 3600, name: 'ana'),
    this.refusal,
    this.refusesCookie = false,
    this.refusesKey = false,
    this.offer = const SignInMethods(methods: ['password'], certificate: false),
    this.offerRefusal,
  });

  final SignInAnswer answer;
  ApiRefusal? refusal;

  /// Whether the node sets no cookie, as one with no public URL of its own: 403 `foreign_origin`.
  bool refusesCookie;

  /// Whether checking a bearer key against `/api/v1/libraries` answers 401.
  bool refusesKey;
  SignInMethods? offer;
  ApiRefusal? offerRefusal;
  final List<(String, String)> passwords = [];
  final List<String?> tokens = [];
  final List<bool> cookies = [];
  final List<bool> certificates = [];
  final List<Uri> addresses = [];
  void Function()? _lastUnauthorized;

  @override
  Future<SignInMethods?> signInMethods() async {
    asked.add('sign-in methods');
    if (offerRefusal != null) throw offerRefusal!;
    return offer;
  }

  @override
  Future<SignInAnswer> signInWithPassword(String name, String password, {bool cookie = false}) async {
    passwords.add((name, password));
    cookies.add(cookie);
    return _answer(cookie);
  }

  @override
  Future<SignInAnswer> signInWithCertificate({bool cookie = false}) async {
    certificates.add(cookie);
    return _answer(cookie);
  }

  @override
  Future<List<LibraryInfo>> libraries() async {
    if (refusesKey) {
      asked.add('libraries');
      _lastUnauthorized?.call();
      throw const ApiRefusal(401, 'unauthorized', code: 'unauthorized');
    }
    return super.libraries();
  }

  SignInAnswer _answer(bool cookie) {
    if (refusal != null) throw refusal!;
    if (cookie && refusesCookie) throw const ApiRefusal(403, 'not this page', code: 'foreign_origin');
    return answer;
  }

  AreytoApi makeApi(Uri base, String? token, void Function() onUnauthorized) {
    tokens.add(token);
    addresses.add(base);
    _lastUnauthorized = onUnauthorized;
    return this;
  }
}

Future<void> fill(WidgetTester tester, String account, String secret) async {
  await tester.pumpAndSettle();
  await tester.enterText(find.byKey(const ValueKey('sign-in-account')), account);
  await tester.enterText(find.byKey(const ValueKey('sign-in-secret-password')), secret);
  await tester.pump();
  await tester.tap(find.byKey(const ValueKey('sign-in-submit')));
  await tester.pump();
  await tester.pump();
}

Widget screen(
  FakeDoor door,
  ValueChanged<NodeSession> onSignedIn, {
  bool cookie = false,
  bool askAddress = false,
  bool served = false,
  VoidCallback? onUnauthorized,
}) => MaterialApp(
  home: NodeSignIn(
    node: askAddress ? null : node,
    makeApi: door.makeApi,
    onSignedIn: onSignedIn,
    onUnauthorized: onUnauthorized,
    cookie: cookie,
    servedByNode: served,
  ),
);

/// The app opening at [route], asking [resume] who the browser is signed in as.
Widget opening(FakeDoor door, SessionResume resume, {String route = '/', bool served = false}) => AreytoApp(
  node: node,
  servedByNode: served,
  resume: resume,
  makeApi: door.makeApi,
  routes: addressRouteInformationProvider(TestAddress(route)),
  layout: MemoryLayoutStore(),
);

void main() {
  const caneyStrings = SignInStrings();

  testWidgets('password alone: no method tabs, signs in for a token sent as bearer', (tester) async {
    final door = FakeDoor();
    NodeSession? session;
    await tester.pumpWidget(screen(door, (s) => session = s));
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('sign-in-tab-password')), findsNothing, reason: 'one method needs no tabs');
    await fill(tester, 'ana', 'secret');

    expect(door.passwords, [('ana', 'secret')]);
    expect(door.tokens, [null, 'tok']);
    expect(session, isNotNull);
    expect(session!.lasts, const Duration(hours: 1));
    expect(session!.signedIn, isTrue);
    expect(session!.name, 'ana');
  });

  testWidgets('certificate alone with one sent signs in over its route', (tester) async {
    final door = FakeDoor(
      offer: const SignInMethods(methods: ['certificate'], certificate: true),
      answer: const SignInAnswer(token: 'cert-tok', seconds: 1800, name: 'bea'),
    );
    NodeSession? session;
    await tester.pumpWidget(screen(door, (s) => session = s));
    await tester.pumpAndSettle();

    expect(find.byKey(const ValueKey('sign-in-account')), findsNothing);
    expect(find.text(caneyStrings.certificateNote), findsOneWidget);
    expect(find.text(strings.certificateRequired), findsNothing);

    await tester.tap(find.byKey(const ValueKey('sign-in-submit')));
    await tester.pumpAndSettle();

    expect(door.certificates, [false]);
    expect(door.passwords, isEmpty);
    expect(door.tokens, [null, 'cert-tok']);
    expect(session, isNotNull);
    expect(session!.name, 'bea');
    expect(session!.lasts, const Duration(minutes: 30));
  });

  testWidgets('certificate alone with none sent says what is needed, and Try again retries it', (tester) async {
    final door = FakeDoor(
      offer: const SignInMethods(methods: ['certificate'], certificate: false),
      refusal: const ApiRefusal(401, 'no cert', code: 'no_certificate'),
    );
    NodeSession? session;
    await tester.pumpWidget(screen(door, (s) => session = s));
    await tester.pumpAndSettle();

    expect(find.text(strings.certificateRequired), findsOneWidget);
    expect(find.byKey(const ValueKey('sign-in-submit')), findsOneWidget);

    await tester.tap(find.byKey(const ValueKey('sign-in-submit')));
    await tester.pumpAndSettle();
    expect(find.text(strings.certificateRequired), findsOneWidget, reason: 'asked again, the node still saw none');
    expect(find.text(caneyStrings.certificateRetry), findsOneWidget);
    expect(session, isNull);

    door.refusal = null;
    await tester.tap(find.byKey(const ValueKey('sign-in-submit')));
    await tester.pumpAndSettle();
    expect(door.certificates, [false, false]);
    expect(session, isNotNull);
  });

  testWidgets('both methods: tabs follow the node order, and a certificate is left out when none was sent', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(800, 800);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);

    final certFirst = FakeDoor(offer: const SignInMethods(methods: ['certificate', 'password'], certificate: true));
    NodeSession? session;
    await tester.pumpWidget(screen(certFirst, (s) => session = s));
    await tester.pumpAndSettle();

    final certTab = find.byKey(const ValueKey('sign-in-tab-certificate'));
    final passTab = find.byKey(const ValueKey('sign-in-tab-password'));
    expect(certTab, findsOneWidget);
    expect(passTab, findsOneWidget);
    final screenWidget = tester.widget<SignInScreen>(find.byType(SignInScreen));
    expect(screenWidget.methods.map((m) => m.kind).toList(), [
      SignInMethodKind.certificate,
      SignInMethodKind.password,
    ], reason: 'tabs keep the node\'s order');
    final certPos = tester.getTopLeft(certTab);
    final passPos = tester.getTopLeft(passTab);
    expect(
      certPos.dy < passPos.dy || (certPos.dy == passPos.dy && certPos.dx < passPos.dx),
      isTrue,
      reason: 'certificate tab precedes password tab in reading order',
    );
    expect(find.byKey(const ValueKey('sign-in-account')), findsNothing, reason: 'certificate is selected first');

    expect(find.descendant(of: passTab, matching: find.text(strings.passwordTab)), findsOneWidget);
    expect(find.text(caneyStrings.certificateButton), findsOneWidget, reason: 'nothing was tried yet');
    expect(find.text(caneyStrings.certificateRetry), findsNothing);

    await tester.tap(passTab);
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('sign-in-account')), findsOneWidget);
    expect(find.text(strings.passwordOrKey), findsOneWidget, reason: 'the field says that a key does too');

    await tester.tap(certTab);
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('sign-in-submit')));
    await tester.pumpAndSettle();
    expect(certFirst.certificates, [false]);
    expect(session, isNotNull);

    // Password first, with no certificate carried: caney drops certificate and shows password alone.
    final noCert = FakeDoor(offer: const SignInMethods(methods: ['password', 'certificate'], certificate: false));
    await tester.pumpWidget(const SizedBox());
    await tester.pumpWidget(screen(noCert, (_) {}));
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('sign-in-tab-certificate')), findsNothing);
    expect(find.byKey(const ValueKey('sign-in-tab-password')), findsNothing);
    expect(find.byKey(const ValueKey('sign-in-account')), findsOneWidget);
  });

  testWidgets('each refusal shows plain words', (tester) async {
    Future<void> check(ApiRefusal refusal, String expected, {bool certificate = true}) async {
      final door = FakeDoor(
        offer: SignInMethods(methods: [certificate ? 'certificate' : 'password'], certificate: certificate),
        refusal: refusal,
      );
      NodeSession? session;
      await tester.pumpWidget(const SizedBox());
      await tester.pumpWidget(screen(door, (s) => session = s));
      if (certificate) {
        await tester.pumpAndSettle();
        await tester.tap(find.byKey(const ValueKey('sign-in-submit')));
        await tester.pumpAndSettle();
      } else {
        await fill(tester, 'ana', 'wrong');
      }
      expect(find.text(expected), findsOneWidget, reason: 'for ${refusal.status} ${refusal.code}');
      expect(session, isNull);
    }

    await check(
      const ApiRefusal(401, 'unauthorized', code: 'unauthorized'),
      caneyStrings.refusal('failed', SignInMethodKind.password)!,
      certificate: false,
    );
    await check(const ApiRefusal(401, 'unpinned', code: 'unpinned'), strings.certificateNotEnrolled);
    await check(
      const ApiRefusal(401, 'expired', code: 'expired'),
      caneyStrings.refusal('certificate_expired', SignInMethodKind.certificate)!,
    );
    await check(
      const ApiRefusal(401, 'no cert', code: 'no_certificate'),
      caneyStrings.refusal('no_certificate', SignInMethodKind.certificate)!,
    );
    await check(
      const ApiRefusal(403, 'not offered', code: 'not_offered'),
      caneyStrings.refusal('not_offered', SignInMethodKind.certificate)!,
    );
    await check(
      const ApiRefusal(429, 'too many', code: 'too_many_tries'),
      caneyStrings.refusal('too_many_attempts', SignInMethodKind.certificate)!,
    );
    await check(
      const ApiRefusal(503, 'unavailable', code: 'unavailable'),
      caneyStrings.refusal('unavailable', SignInMethodKind.certificate)!,
    );
    await check(
      const ApiRefusal(500, 'internal', code: 'internal'),
      caneyStrings.refusal('unavailable', SignInMethodKind.password)!,
      certificate: false,
    );
    await check(const ApiRefusal(0, 'connection refused'), strings.nodeUnreachable, certificate: false);
  });

  testWidgets('too many tries with Retry-After counts down and holds attempts until it ends', (tester) async {
    final door = FakeDoor(
      refusal: const ApiRefusal(429, 'wait', code: 'too_many_tries', retryAfter: Duration(seconds: 3)),
    );
    NodeSession? session;
    await tester.pumpWidget(screen(door, (s) => session = s));
    await fill(tester, 'ana', 'wrong');

    final tooMany = caneyStrings.refusal('too_many_attempts', SignInMethodKind.password)!;
    expect(find.text('$tooMany ${caneyStrings.waitCountdown(3)}'), findsOneWidget);
    expect(tester.widget<FilledButton>(find.byKey(const ValueKey('sign-in-submit'))).onPressed, isNull);

    await tester.pump(const Duration(seconds: 1));
    expect(find.text('$tooMany ${caneyStrings.waitCountdown(2)}'), findsOneWidget);
    await tester.pump(const Duration(seconds: 2));
    expect(find.text(caneyStrings.waitOver), findsOneWidget);
    expect(session, isNull);

    door.refusal = null;
    await tester.enterText(find.byKey(const ValueKey('sign-in-secret-password')), 'secret');
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey('sign-in-submit')));
    await tester.pumpAndSettle();
    expect(session, isNotNull);
  });

  testWidgets('unknown methods are left out, and none left says so in words', (tester) async {
    final mixed = FakeDoor(offer: const SignInMethods(methods: ['tv_code', 'passkey', 'password'], certificate: false));
    await tester.pumpWidget(screen(mixed, (_) {}));
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('sign-in-account')), findsOneWidget);
    expect(find.byKey(const ValueKey('sign-in-tab-password')), findsNothing);

    final onlyUnknown = FakeDoor(offer: const SignInMethods(methods: ['tv_code'], certificate: false));
    await tester.pumpWidget(const SizedBox());
    await tester.pumpWidget(screen(onlyUnknown, (_) {}));
    await tester.pumpAndSettle();
    expect(find.text(caneyStrings.notUsable), findsOneWidget);
    expect(find.byKey(const ValueKey('sign-in-retry')), findsOneWidget);

    final none = FakeDoor(offer: const SignInMethods(methods: [], certificate: false));
    await tester.pumpWidget(const SizedBox());
    await tester.pumpWidget(screen(none, (_) {}));
    await tester.pumpAndSettle();
    expect(find.text(caneyStrings.nothingSetUp), findsOneWidget);
    expect(find.byKey(const ValueKey('sign-in-retry')), findsOneWidget);
  });

  testWidgets('an older node with 404, 405 or a non-model answer offers password', (tester) async {
    for (final (offer, refusal) in [
      (null, const ApiRefusal(404, 'not found', code: 'not_found')),
      (null, const ApiRefusal(405, 'method not allowed', code: 'method_not_allowed')),
      (null, null),
    ]) {
      final door = FakeDoor(offer: offer, offerRefusal: refusal);
      NodeSession? session;
      await tester.pumpWidget(const SizedBox());
      await tester.pumpWidget(screen(door, (s) => session = s));
      await fill(tester, 'ana', 'secret');
      expect(session, isNotNull);
      expect(door.passwords, [('ana', 'secret')]);
    }
  });

  testWidgets('a node not reached on offer says so, and Try again reaches it once it answers', (tester) async {
    final door = FakeDoor(offerRefusal: const ApiRefusal(0, 'connection refused'));
    await tester.pumpWidget(screen(door, (_) {}));
    await tester.pumpAndSettle();

    expect(find.text(strings.nodeUnreachable), findsOneWidget);
    expect(find.byKey(const ValueKey('sign-in-retry')), findsOneWidget);
    expect(find.byKey(const ValueKey('change-node')), findsOneWidget, reason: 'way back while unreachable');

    door.offerRefusal = null;
    await tester.tap(find.byKey(const ValueKey('sign-in-retry')));
    await tester.pumpAndSettle();
    expect(find.byType(SignInScreen), findsOneWidget);
    expect(find.byKey(const ValueKey('sign-in-account')), findsOneWidget);
  });

  testWidgets('the address step leads to sign-in, and Change node returns from sign-in or unreachable', (tester) async {
    final door = FakeDoor(offerRefusal: const ApiRefusal(0, 'connection refused'));
    await tester.pumpWidget(screen(door, (_) {}, askAddress: true));
    await tester.pumpAndSettle();

    expect(find.text(strings.connect), findsOneWidget);
    await tester.enterText(find.byType(TextField), 'first.test:8650');
    await tester.tap(find.text(strings.connect));
    await tester.pumpAndSettle();
    expect(find.text(strings.nodeUnreachable), findsOneWidget);
    expect(door.addresses.last, Uri.parse('http://first.test:8650'));

    await tester.tap(find.byKey(const ValueKey('change-node')));
    await tester.pumpAndSettle();
    expect(find.text(strings.connect), findsOneWidget);

    door.offerRefusal = null;
    await tester.enterText(find.byType(TextField), 'https://second.test/areyto/');
    await tester.tap(find.text(strings.connect));
    await tester.pumpAndSettle();
    expect(find.byType(SignInScreen), findsOneWidget);
    expect(door.addresses.last, Uri.parse('https://second.test/areyto'));

    await tester.tap(find.byKey(const ValueKey('change-node')));
    await tester.pumpAndSettle();
    expect(find.text(strings.connect), findsOneWidget);
  });

  testWidgets('an app its node served offers no other node, on the sign-in or where the node is not reached', (
    tester,
  ) async {
    final changeNode = find.byKey(const ValueKey('change-node'));
    final door = FakeDoor(offerRefusal: const ApiRefusal(0, 'connection refused'));
    await tester.pumpWidget(screen(door, (_) {}, served: true));
    await tester.pumpAndSettle();
    expect(find.text(strings.nodeUnreachable), findsOneWidget);
    expect(changeNode, findsNothing);
    expect(find.byType(AppBar), findsNothing);

    door.offerRefusal = null;
    await tester.tap(find.byKey(const ValueKey('sign-in-retry')));
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('sign-in-account')), findsOneWidget);
    expect(changeNode, findsNothing);
    expect(find.byType(AppBar), findsNothing);

    // The app's own door, before the sign-in screen: nobody could be asked who the browser is.
    await tester.pumpWidget(const SizedBox());
    var asked = 0;
    await tester.pumpWidget(
      opening(door, served: true, (base, _, _) async {
        if (asked++ == 0) throw const ApiRefusal(0, 'connection refused');
        return null;
      }),
    );
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('try-again')), findsOneWidget);
    expect(find.text(strings.changeNode), findsNothing);
    await tester.tap(find.byKey(const ValueKey('try-again')));
    await tester.pumpAndSettle();
    expect(find.byType(SignInScreen), findsOneWidget);
    expect(changeNode, findsNothing);
  });

  testWidgets('a key in the password field is the bearer as it is, and a refused key says so without ending anything', (
    tester,
  ) async {
    final door = FakeDoor();
    NodeSession? session;
    await tester.pumpWidget(screen(door, (s) => session = s));
    await fill(tester, 'anyone', 'ck_abc');

    expect(door.passwords, isEmpty, reason: 'a key is not sent as a password');
    expect(door.tokens, [null, 'ck_abc']);
    expect(door.asked, contains('libraries'), reason: 'the key is checked against the node');
    expect(session!.signedIn, isFalse);

    var ended = 0;
    final badKey = FakeDoor(refusesKey: true);
    session = null;
    await tester.pumpWidget(const SizedBox());
    await tester.pumpWidget(screen(badKey, (s) => session = s, onUnauthorized: () => ended++));
    await fill(tester, 'anyone', 'ck_wrong');
    expect(find.text(strings.keyRefused), findsOneWidget);
    expect(session, isNull);
    expect(ended, 0, reason: 'a refused key check is not a lapsed session');
  });

  testWidgets('a sign-in that lapses, the node saying so, asks for sign-in again, at the same node', (tester) async {
    final api = FakeApi()..accountAnswer = null;
    await tester.pumpWidget(
      AreytoApp(
        session: NodeSession(api: api, base: node, lasts: const Duration(seconds: 5)),
        makeApi: (_, _, _) => api,
      ),
    );
    await tester.pump();
    expect(find.byType(SignInScreen), findsNothing);

    await tester.pump(const Duration(seconds: 4));
    expect(find.byType(SignInScreen), findsNothing);
    await tester.pump(const Duration(seconds: 2));
    await tester.pumpAndSettle();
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
        makeApi: (_, _, _) => api,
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
    await tester.pumpAndSettle();
    expect(api.asked.where((a) => a == 'account'), hasLength(2));
    expect(find.byType(SignInScreen), findsOneWidget);
    expect(find.text(strings.signInLapsed), findsOneWidget);
  });

  testWidgets('a page left open when the sign-in ends is read again as who signs in next', (tester) async {
    final first = FakeApi(items: [fakeItem('a', 'tall')]), next = FakeDoor(items: [fakeItem('a', 'tall')]);
    first.accountAnswer = null;
    await tester.pumpWidget(
      AreytoApp(
        session: NodeSession(api: first, base: node, lasts: const Duration(seconds: 5)),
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
    await tester.pumpAndSettle();
    expect(find.byType(SignInScreen), findsOneWidget);
    expect(find.text(strings.signInLapsed), findsOneWidget);
  });

  testWidgets('signing out ends a sign-in on the node; a key is only forgotten', (tester) async {
    final api = FakeApi();
    await tester.pumpWidget(
      AreytoApp(
        session: NodeSession(api: api, base: node, lasts: const Duration(hours: 1)),
        makeApi: (_, _, _) => api,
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
        makeApi: (_, _, _) => keyed,
      ),
    );
    await tester.pump();
    await fromAccountMenu(tester, 'sign-out');
    await tester.pump();
    expect(keyed.asked, isNot(contains('sign-out')));
    expect(find.byType(SignInScreen), findsOneWidget);
  });

  testWidgets(
    'where the browser keeps the sign-in, password and certificate use its cookie and fall back on foreign_origin',
    (tester) async {
      final pwCookie = FakeDoor();
      NodeSession? session;
      await tester.pumpWidget(screen(pwCookie, (s) => session = s, cookie: true));
      await fill(tester, 'ana', 'secret');
      expect(pwCookie.cookies, [true]);
      expect(pwCookie.tokens, [null, null], reason: 'the client sends no bearer: the browser sends its cookie');
      expect(session!.signedIn, isTrue);
      expect(session!.lasts, const Duration(hours: 1));

      final pwFallback = FakeDoor(refusesCookie: true);
      session = null;
      await tester.pumpWidget(const SizedBox());
      await tester.pumpWidget(screen(pwFallback, (s) => session = s, cookie: true));
      await fill(tester, 'ana', 'secret');
      expect(pwFallback.cookies, [true, false]);
      expect(pwFallback.tokens, [null, 'tok']);
      expect(session!.signedIn, isTrue);

      final certCookie = FakeDoor(offer: const SignInMethods(methods: ['certificate'], certificate: true));
      session = null;
      await tester.pumpWidget(const SizedBox());
      await tester.pumpWidget(screen(certCookie, (s) => session = s, cookie: true));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('sign-in-submit')));
      await tester.pumpAndSettle();
      expect(certCookie.certificates, [true]);
      expect(certCookie.tokens, [null, null]);
      expect(session!.signedIn, isTrue);

      final certFallback = FakeDoor(
        offer: const SignInMethods(methods: ['certificate'], certificate: true),
        refusesCookie: true,
      );
      session = null;
      await tester.pumpWidget(const SizedBox());
      await tester.pumpWidget(screen(certFallback, (s) => session = s, cookie: true));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('sign-in-submit')));
      await tester.pumpAndSettle();
      expect(certFallback.certificates, [true, false]);
      expect(certFallback.tokens, [null, 'tok']);
      expect(session!.signedIn, isTrue);
    },
  );

  testWidgets('a key stays a bearer in memory where the browser keeps sign-ins', (tester) async {
    final door = FakeDoor();
    await tester.pumpWidget(screen(door, (_) {}, cookie: true));
    await fill(tester, 'anyone', 'ck_abc');
    expect(door.passwords, isEmpty);
    expect(door.tokens, [null, 'ck_abc']);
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
    answer.complete(NodeSession(api: door, base: node, lasts: const Duration(hours: 1)));
    await tester.pump();
    expect(find.byType(SignInScreen), findsNothing);
    await tester.pumpAndSettle();
    expect(find.byType(ItemPage), findsOneWidget);
    expect(door.asked, contains('item abc'));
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
    expect(door.asked, contains('item abc'));
  });

  testWidgets('a node that cannot be reached says so, offers Change node, and asks again; it is not signed out', (
    tester,
  ) async {
    final door = FakeDoor();
    var asked = 0;
    await tester.pumpWidget(
      opening(door, (base, _, _) async {
        if (asked++ == 0) throw const ApiRefusal(0, 'connection refused');
        return NodeSession(api: door, base: node, lasts: const Duration(hours: 1));
      }),
    );
    await tester.pumpAndSettle();
    expect(find.text(strings.nodeUnreachable), findsOneWidget);
    expect(find.text(strings.changeNode), findsOneWidget);
    expect(find.byType(SignInScreen), findsNothing);
    await tester.tap(find.byKey(const ValueKey('try-again')));
    await tester.pumpAndSettle();
    expect(asked, 2);
    expect(find.text(strings.nodeUnreachable), findsNothing);
    expect(find.byType(SignInScreen), findsNothing);
    expect(find.byKey(const ValueKey('search')), findsOneWidget, reason: 'the catalog');

    // From unreachable, Change node goes back to the address step.
    await tester.pumpWidget(const SizedBox());
    await tester.pumpWidget(opening(door, (base, _, _) async => throw const ApiRefusal(0, 'connection refused')));
    await tester.pumpAndSettle();
    await tester.tap(find.text(strings.changeNode));
    await tester.pumpAndSettle();
    expect(find.text(strings.connect), findsOneWidget);
  });

  testWidgets('the lapse timer counts the seconds the browser\'s sign-in has left', (tester) async {
    final door = FakeDoor();
    door.accountAnswer = null;
    await tester.pumpWidget(
      opening(door, (base, _, _) async => NodeSession(api: door, base: node, lasts: const Duration(seconds: 5))),
    );
    await tester.pump();
    await tester.pump();
    expect(find.byType(SignInScreen), findsNothing);
    await tester.pump(const Duration(seconds: 6));
    await tester.pumpAndSettle();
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
