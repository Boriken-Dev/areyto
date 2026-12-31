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
import 'package:caney/sign_in.dart';
import 'package:caney/testing.dart' show addressRouteInformationProvider;
import 'package:caney_access/caney_access.dart' show SignInCall, SignInRequest;
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:http/testing.dart';
import 'package:material_ui/material_ui.dart';

import 'support/app.dart';
import 'support/fake_api.dart';

http.Response wire(Object? value, {int status = 200}) =>
    http.Response.bytes(dartToWire(value), status, headers: {'content-type': wireMediaType});

final Uri node = Uri.parse('http://node.test:8650');

/// A node's answers, as it sends them.
Map<String, Object?> offers(List<String> methods, {bool certificate = false}) => {
  'kind': 'more',
  'methods': methods,
  'next': false,
  'certificate': certificate,
};

Map<String, Object?> refuses(String reason, {int? again}) => {
  'kind': 'refused',
  'reason': reason,
  'ended': false,
  'again_in_s': ?again,
};

Map<String, Object?> signsIn({String? token = 'tok', int? seconds = 3600, String name = 'ana'}) => {
  'kind': 'done',
  'data': {'token': ?token, 'seconds': seconds, 'name': name, 'rights': <String>[]},
};

/// A node's sign-in as the screen reaches it: what it was asked, and what it answers.
class FakeDoor extends FakeApi {
  FakeDoor({
    super.items,
    this.answer,
    this.refusal,
    this.unreachable = false,
    this.refusesCookie = false,
    this.refusesKey = false,
    this.offer,
    this.offerUnreachable = false,
    this.status = 200,
  });

  /// The status every answer of a sign-in comes with.
  int status;

  /// What a sign-in that passes answers.
  Object? answer;

  /// What every try answers while it is set.
  Object? refusal;

  /// Whether a try finds no node.
  bool unreachable;

  /// Whether the node sets no cookie, as one with no public URL of its own: `foreign_origin`.
  bool refusesCookie;

  /// Whether checking a bearer key against `/api/v1/libraries` answers 401.
  bool refusesKey;

  /// What the first question answers; a password alone when unset.
  Object? offer;
  bool offerUnreachable;
  int offered = 0;
  final List<(String, String)> passwords = [];
  final List<String?> tokens = [];
  final List<bool> cookies = [];
  final List<bool> certificates = [];
  final List<Uri> addresses = [];
  void Function()? _lastUnauthorized;

  @override
  Future<(int, Object?)> signIn(SignInRequest request, {required Future<void> givenUp, bool cookie = false}) async =>
      (status, await _signIn(request, cookie));

  Future<Object?> _signIn(SignInRequest request, bool cookie) async {
    switch (request.call) {
      case SignInCall.offer:
        offered++;
        if (offerUnreachable) throw const ApiRefusal(0, 'connection refused');
        return offer ?? offers(['password']);
      case SignInCall.password:
        passwords.add((request.body['name']! as String, request.body['password']! as String));
        cookies.add(cookie);
      case SignInCall.certificate:
        certificates.add(cookie);
      default:
        fail('asked for ${request.call}');
    }
    if (unreachable) throw const ApiRefusal(0, 'connection refused');
    if (refusal != null) return refusal;
    if (cookie && refusesCookie) return refuses('foreign_origin');
    return answer ?? signsIn();
  }

  @override
  Future<List<LibraryInfo>> libraries({Future<void>? cancel}) async {
    if (refusesKey) {
      asked.add('libraries');
      _lastUnauthorized?.call();
      throw const ApiRefusal(401, 'unauthorized', code: 'unauthorized');
    }
    return super.libraries(cancel: cancel);
  }

  AreytoApi makeApi(Uri base, String? token, void Function() onUnauthorized) {
    tokens.add(token);
    addresses.add(base);
    _lastUnauthorized = onUnauthorized;
    return this;
  }
}

/// A real node's sign-in and sign-out: it signs the browser in until a sign-out succeeds, and answers each sign-out as
/// [answers] says, in turn: `null` ends the sign-in, a refusal refuses, a future keeps it waiting.
class LeavingDoor extends FakeDoor {
  LeavingDoor(this.answers) : super(offer: signsIn(token: null));

  final List<Object?> answers;
  int signOuts = 0;

  /// The sign-outs whose requests the app ended.
  int ended = 0;

  @override
  Future<void> signOut({bool everywhere = false, Future<void>? cancel}) async {
    await super.signOut(everywhere: everywhere);
    unawaited(cancel?.then((_) => ended++));
    final answer = answers[signOuts++];
    if (answer is Future<void>) await answer;
    if (answer is ApiRefusal) {
      if (answer.unauthorized) offer = null;
      throw answer;
    }
    offer = null;
  }
}

/// Waits a moment: the screen that asks turns a wheel meanwhile, so it does not settle until it gives up.
Future<void> aMoment(WidgetTester tester) async {
  await tester.pump();
  await tester.pump(const Duration(seconds: 1));
}

/// Signs out of a catalog the browser's cookie opened at [door], and waits a moment.
Future<void> leave(WidgetTester tester, LeavingDoor door, {String entry = 'sign-out', bool served = true}) async {
  await tester.pumpWidget(const SizedBox());
  await tester.pumpWidget(
    opening(
      door,
      served: served,
      (base, _, _) async => NodeSession(api: door, base: node, lasts: const Duration(hours: 1), cookie: true),
    ),
  );
  await tester.pumpAndSettle();
  await tester.tap(find.byKey(const ValueKey('account')));
  await tester.pumpAndSettle();
  await tester.tap(find.byKey(ValueKey(entry)));
  await aMoment(tester);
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
  Uri? at,
}) => MaterialApp(
  home: NodeSignIn(
    node: askAddress ? null : at ?? node,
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
  routes: addressRouteInformationProvider(TestPageAddress(route)),
  follows: true,
  layout: MemoryLayoutStore(),
);

void main() {
  const caneyStrings = SignInStrings();
  final signInField = find.byKey(const ValueKey('sign-in-account'));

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

  testWidgets('leaving an attempt aborts its request and reconnecting clears its late cookie before signing in', (
    tester,
  ) async {
    final lateReply = Completer<void>();
    final calls = <String>[];
    final kept = <String?>[];
    var aborted = false;
    var clientsMade = 0;
    String? browserCookie;
    http.StreamedResponse reply(Object? value) =>
        http.StreamedResponse(Stream.value(dartToWire(value)), 200, headers: {'content-type': wireMediaType});
    final client = MockClient.streaming((request, body) async {
      calls.add(request.method);
      switch (request.method) {
        case 'GET':
          if (browserCookie case final name?) return reply(signsIn(token: null, name: name));
          return reply(offers(['password']));
        case 'POST':
          expect(request.url.queryParameters['cookie'], 'true');
          final credentials = wireToDart(await body.toBytes()) as Map;
          final name = credentials['name'] as String;
          if (name == 'ana') {
            unawaited((request as http.Abortable).abortTrigger!.then<void>((_) => aborted = true));
            await lateReply.future;
          }
          // The browser may have applied the headers before the response body was aborted.
          browserCookie = name;
          return reply(signsIn(token: null, name: name));
        case 'DELETE':
          browserCookie = null;
          return http.StreamedResponse(const Stream.empty(), 204);
        default:
          fail('unexpected sign-in request');
      }
    });
    await tester.pumpWidget(
      MaterialApp(
        home: NodeSignIn(
          node: node,
          cookie: true,
          servedByNode: false,
          makeApi: (base, token, refused) {
            clientsMade++;
            return HttpAreytoApi(base: base, token: token, client: client, onUnauthorized: refused);
          },
          onSignedIn: (session) => kept.add(session.name),
        ),
      ),
    );
    await fill(tester, 'ana', 'secret');
    expect(calls, ['GET', 'POST']);
    await tester.tap(find.byKey(const ValueKey('change-node')));
    await tester.pumpAndSettle();
    expect(aborted, isTrue);
    expect(kept, isEmpty);

    await tester.tap(find.text(strings.connect));
    await tester.pump();
    expect(calls, ['GET', 'POST']);

    lateReply.complete();
    await tester.pumpAndSettle();
    expect(calls, ['GET', 'POST', 'DELETE', 'GET']);
    expect(browserCookie, isNull);
    expect(kept, isEmpty);
    expect(clientsMade, 1, reason: 'only the guest client was built');

    await fill(tester, 'bea', 'secret');
    await tester.pumpAndSettle();
    expect(browserCookie, 'bea');
    expect(kept, ['bea']);
    expect(clientsMade, 2);
  });

  testWidgets('certificate alone with one sent signs in over its route', (tester) async {
    final door = FakeDoor(
      offer: offers(['certificate'], certificate: true),
      answer: signsIn(token: 'cert-tok', seconds: 1800, name: 'bea'),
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
    final door = FakeDoor(offer: offers(['certificate']), refusal: refuses('no_certificate'));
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

    final certFirst = FakeDoor(offer: offers(['certificate', 'password'], certificate: true));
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
    final noCert = FakeDoor(offer: offers(['password', 'certificate']));
    await tester.pumpWidget(const SizedBox());
    await tester.pumpWidget(screen(noCert, (_) {}));
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('sign-in-tab-certificate')), findsNothing);
    expect(find.byKey(const ValueKey('sign-in-tab-password')), findsNothing);
    expect(find.byKey(const ValueKey('sign-in-account')), findsOneWidget);
  });

  testWidgets('each refusal shows plain words', (tester) async {
    Future<void> check(String? reason, String expected, {bool certificate = true}) async {
      final door = FakeDoor(
        offer: offers([certificate ? 'certificate' : 'password'], certificate: certificate),
        refusal: reason == null ? null : refuses(reason),
        unreachable: reason == null,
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
      expect(find.text(expected), findsOneWidget, reason: 'for $reason');
      expect(session, isNull);
    }

    const password = SignInMethodKind.password, certificate = SignInMethodKind.certificate;
    await check('failed', caneyStrings.refusal('failed', password)!, certificate: false);
    await check('certificate_not_enrolled', strings.certificateNotEnrolled);
    for (final reason in ['certificate_expired', 'no_certificate', 'not_offered', 'too_many_attempts', 'unavailable']) {
      await check(reason, caneyStrings.refusal(reason, certificate)!);
    }
    await check('unavailable', caneyStrings.refusal('unavailable', password)!, certificate: false);
    await check('a_word_of_a_newer_node', caneyStrings.unknownReason);
    await check(null, strings.nodeUnreachable, certificate: false);
  });

  testWidgets('a wait the node names counts down and holds attempts until it ends', (tester) async {
    final door = FakeDoor(refusal: refuses('too_many_attempts', again: 3));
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
    final mixed = FakeDoor(offer: offers(['tv_code', 'passkey', 'password']));
    await tester.pumpWidget(screen(mixed, (_) {}));
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('sign-in-account')), findsOneWidget);
    expect(find.byKey(const ValueKey('sign-in-tab-password')), findsNothing);

    final onlyUnknown = FakeDoor(offer: offers(['tv_code']));
    await tester.pumpWidget(const SizedBox());
    await tester.pumpWidget(screen(onlyUnknown, (_) {}));
    await tester.pumpAndSettle();
    expect(find.text(caneyStrings.notUsable), findsOneWidget);
    expect(find.byKey(const ValueKey('sign-in-retry')), findsOneWidget);

    final none = FakeDoor(offer: offers([]));
    await tester.pumpWidget(const SizedBox());
    await tester.pumpWidget(screen(none, (_) {}));
    await tester.pumpAndSettle();
    expect(find.text(caneyStrings.nothingSetUp), findsOneWidget);
    expect(find.byKey(const ValueKey('sign-in-retry')), findsOneWidget);
  });

  testWidgets('what answers in another shape is said to be newer or no sign-in, once', (tester) async {
    const missing = {'error': 'no such path', 'code': 'not_found'};
    final root = Uri.parse('http://node.test:8650'), under = Uri.parse('http://node.test:8650/areyto');
    for (final (base, status, answer, words) in [
      (root, 404, missing, strings.noSignIn),
      (under, 404, missing, strings.noSignIn),
      (root, 200, {'hello': 'world'}, strings.noSignIn),
      (root, 200, {'kind': 'riddle', 'methods': <String>[]}, strings.nodeNewer),
    ]) {
      final door = FakeDoor(offer: answer, status: status);
      await tester.pumpWidget(const SizedBox());
      await tester.pumpWidget(screen(door, (_) => fail('signed in'), at: base));
      await tester.pumpAndSettle();
      final why = '$status $answer at $base';
      expect(find.text(words), findsOneWidget, reason: why);
      expect(find.text(strings.nodeUnreachable), findsNothing, reason: why);
      expect(signInField, findsNothing, reason: why);
      expect(door.offered, 1);

      door
        ..offer = null
        ..status = 200;
      await tester.tap(find.byKey(const ValueKey('sign-in-retry')));
      await tester.pumpAndSettle();
      expect(signInField, findsOneWidget, reason: 'updated meanwhile');
    }
  });

  testWidgets('a proxy 503 HTML page is unreachable at offer and password, while 200 HTML is no sign-in', (
    tester,
  ) async {
    http.Response html(int status) =>
        http.Response('<html><body>proxy</body></html>', status, headers: {'content-type': 'text/html'});
    var offerDown = true;
    var passwordDown = false;
    final client = MockClient((request) async {
      if (request.method == 'GET') return offerDown ? html(503) : wire(offers(['password']));
      if (request.method == 'POST') return passwordDown ? html(503) : wire(signsIn());
      fail('unexpected ${request.method}');
    });
    NodeSession? session;
    await tester.pumpWidget(
      MaterialApp(
        home: NodeSignIn(
          node: node,
          cookie: false,
          makeApi: (base, token, refused) =>
              HttpAreytoApi(base: base, token: token, client: client, onUnauthorized: refused),
          onSignedIn: (s) => session = s,
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text(strings.nodeUnreachable), findsOneWidget);
    expect(find.text(strings.noSignIn), findsNothing);
    expect(find.byKey(const ValueKey('sign-in-retry')), findsOneWidget);

    offerDown = false;
    passwordDown = true;
    await tester.tap(find.byKey(const ValueKey('sign-in-retry')));
    await tester.pumpAndSettle();
    expect(signInField, findsOneWidget);

    await fill(tester, 'ana', 'secret');
    expect(find.text(strings.nodeUnreachable), findsOneWidget);
    expect(find.text(strings.noSignIn), findsNothing);
    expect(session, isNull);

    passwordDown = false;
    await tester.enterText(find.byKey(const ValueKey('sign-in-secret-password')), 'secret');
    await tester.pump();
    await tester.tap(find.byKey(const ValueKey('sign-in-submit')));
    await tester.pumpAndSettle();
    expect(session, isNotNull);
    expect(session!.name, 'ana');

    // Something else answering 200 HTML is still no sign-in.
    final other = MockClient((_) async => html(200));
    await tester.pumpWidget(const SizedBox());
    await tester.pumpWidget(
      MaterialApp(
        home: NodeSignIn(
          node: node,
          cookie: false,
          makeApi: (base, token, refused) =>
              HttpAreytoApi(base: base, token: token, client: other, onUnauthorized: refused),
          onSignedIn: (_) => fail('signed in'),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text(strings.noSignIn), findsOneWidget);
    expect(find.text(strings.nodeUnreachable), findsNothing);
  });

  testWidgets('a node that cannot offer anything now says why, counting down where it names a wait', (tester) async {
    final door = FakeDoor(offer: refuses('unavailable', again: 2));
    await tester.pumpWidget(screen(door, (_) {}));
    await tester.pump();
    await tester.pump();
    expect(find.textContaining(caneyStrings.waitCountdown(2)), findsOneWidget);
    expect(find.text(strings.nodeUnreachable), findsNothing);
    door.offer = null;
    await tester.pump(const Duration(seconds: 3));
    await tester.tap(find.byKey(const ValueKey('sign-in-retry')));
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('sign-in-account')), findsOneWidget);
  });

  testWidgets('signed in already by the browser\'s cookie, the first question is enough', (tester) async {
    final door = FakeDoor(offer: signsIn(token: null, seconds: 90));
    NodeSession? session;
    await tester.pumpWidget(screen(door, (s) => session = s, cookie: true));
    await tester.pumpAndSettle();
    expect((session!.name, session!.lasts, session!.signedIn), ('ana', const Duration(seconds: 90), true));
    expect(door.tokens, [null, null], reason: 'the cookie signs the page in, and no token was sent');
    expect(door.passwords, isEmpty);
  });

  testWidgets('a node not reached on offer says so, and Try again reaches it once it answers', (tester) async {
    final door = FakeDoor(offerUnreachable: true);
    await tester.pumpWidget(screen(door, (_) {}));
    await tester.pumpAndSettle();

    expect(find.text(strings.nodeUnreachable), findsOneWidget);
    expect(find.byKey(const ValueKey('sign-in-retry')), findsOneWidget);
    expect(find.byKey(const ValueKey('change-node')), findsOneWidget, reason: 'way back while unreachable');

    door.offerUnreachable = false;
    await tester.tap(find.byKey(const ValueKey('sign-in-retry')));
    await tester.pumpAndSettle();
    expect(find.byType(SignInScreen), findsOneWidget);
    expect(find.byKey(const ValueKey('sign-in-account')), findsOneWidget);
  });

  testWidgets('the address step leads to sign-in, and Change node returns from sign-in or unreachable', (tester) async {
    final door = FakeDoor(offerUnreachable: true);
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

    door.offerUnreachable = false;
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
    final door = FakeDoor(offerUnreachable: true);
    await tester.pumpWidget(screen(door, (_) {}, served: true));
    await tester.pumpAndSettle();
    expect(find.text(strings.nodeUnreachable), findsOneWidget);
    expect(changeNode, findsNothing);
    expect(find.byType(AppBar), findsNothing);

    door.offerUnreachable = false;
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
    int asks() => api.asked.where((a) => a == 'account').length;
    // The shell asks once as it opens, for what the account may do.
    final opened = asks();
    await tester.pump(const Duration(seconds: 6));
    await tester.pump();
    expect(asks(), opened + 1);
    expect(find.byType(SignInScreen), findsNothing, reason: 'another tab kept the sign-in going');

    // Signed out elsewhere meanwhile: the node's 60 seconds are counted before it is asked again.
    api.accountAnswer = null;
    await tester.pump(const Duration(seconds: 50));
    expect(asks(), opened + 1);
    expect(find.byType(SignInScreen), findsNothing);
    await tester.pump(const Duration(seconds: 11));
    await tester.pumpAndSettle();
    expect(asks(), opened + 2);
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
        routes: addressRouteInformationProvider(TestPageAddress('/item/a')),
        follows: true,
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

  final tryAgain = find.byKey(const ValueKey('sign-in-retry'));
  final catalog = find.byKey(const ValueKey('search'));

  testWidgets('the node is asked who the browser is only once it has ended the sign-in', (tester) async {
    final ended = Completer<void>();
    final door = LeavingDoor([ended.future]);
    await leave(tester, door);
    expect(find.text(strings.signingOut), findsOneWidget);
    expect(door.offered, 0, reason: 'the cookie still says who signed out');
    ended.complete();
    await tester.pumpAndSettle();
    expect(door.offered, 1);
    expect(signInField, findsOneWidget);
  });

  testWidgets('a sign-out that did not succeed says so, opens nothing, and is asked again by hand', (tester) async {
    for (final Object failure in [
      const ApiRefusal(503, 'unavailable', code: 'unavailable'),
      const ApiRefusal(0, 'connection refused'),
      Completer<void>().future,
    ]) {
      final door = LeavingDoor([failure, failure, null]);
      await leave(tester, door);
      for (var tried = 1; tried <= 2; tried++) {
        // As long as a node that never answers is waited for, and well past it.
        await tester.pump(const Duration(seconds: 11));
        await tester.pump(const Duration(minutes: 2));
        expect(find.text(strings.signOutNotDone), findsOneWidget, reason: '$failure');
        expect((door.signOuts, door.offered), (tried, 0), reason: 'nothing by itself: $failure');
        expect(door.ended, failure is Future ? tried : 0, reason: 'a request given up on is ended: $failure');
        expect(catalog, findsNothing);
        expect(signInField, findsNothing);
        await tester.tap(tryAgain);
        await tester.pump();
      }
      await tester.pumpAndSettle();
      expect((door.signOuts, door.offered), (3, 1), reason: '$failure');
      expect(signInField, findsOneWidget);
    }
  });

  testWidgets('a sign-out refused at another address than the node\'s own says where to sign out', (tester) async {
    final door = LeavingDoor([
      const ApiRefusal(403, 'not this page', code: 'foreign_origin'),
      Completer<void>().future,
    ]);
    await leave(tester, door);
    expect(find.text(strings.signOutElsewhere), findsOneWidget);
    expect(tryAgain, findsOneWidget);
    expect((door.signOuts, door.offered), (1, 0));
    expect(catalog, findsNothing);

    // The next try says what became of it, not of the one before.
    await tester.tap(tryAgain);
    await tester.pump(const Duration(seconds: 11));
    await tester.pump();
    expect(find.text(strings.signOutNotDone), findsOneWidget);
    expect(find.text(strings.signOutElsewhere), findsNothing);
  });

  testWidgets('a sign-in that had ended already is signed out', (tester) async {
    final door = LeavingDoor([const ApiRefusal(401, 'unauthorized', code: 'unauthorized')]);
    await leave(tester, door);
    await tester.pumpAndSettle();
    expect(signInField, findsOneWidget);
    expect(find.text(strings.signInLapsed), findsNothing);
  });

  testWidgets('signing out everywhere is asked again as it was', (tester) async {
    final door = LeavingDoor([const ApiRefusal(503, 'unavailable', code: 'unavailable'), null]);
    await leave(tester, door, entry: 'sign-out-everywhere');
    await tester.tap(find.byKey(const ValueKey('sign-out-everywhere-sure')));
    await tester.pumpAndSettle();
    expect(find.text(strings.signOutNotDone), findsOneWidget);
    await tester.tap(tryAgain);
    await tester.pumpAndSettle();
    expect(door.asked.where((a) => a.startsWith('sign-out')), ['sign-out everywhere', 'sign-out everywhere']);
    expect(signInField, findsOneWidget);
  });

  testWidgets('a sign-out not over holds back its own node and no other', (tester) async {
    final door = LeavingDoor([Completer<void>().future, Completer<void>().future]);
    await leave(tester, door, served: false);
    Future<void> goTo(String address) async {
      await tester.tap(find.text(strings.changeNode));
      await tester.pumpAndSettle();
      await tester.enterText(find.byType(TextField), address);
      await tester.tap(find.text(strings.connect));
      await aMoment(tester);
    }

    await goTo('$node');
    expect(find.text(strings.signingOut), findsOneWidget, reason: 'the same node: its cookie still stands');
    expect(door.offered, 0);
    expect((door.signOuts, door.ended), (2, 1), reason: 'leaving the screen ended its request; coming back asks again');
    door.offer = null;
    await goTo('http://other.test');
    expect(door.offered, 1);
    expect(door.addresses.last, Uri.parse('http://other.test'));
    expect(signInField, findsOneWidget);
    await tester.pump(const Duration(seconds: 11));
    expect(signInField, findsOneWidget, reason: 'what failed there changes nothing here');
  });

  testWidgets('with no cookie nothing waits for the sign-out: its token is forgotten', (tester) async {
    final door = LeavingDoor([Completer<void>().future])..offer = null;
    await tester.pumpWidget(
      AreytoApp(
        session: NodeSession(api: door, base: node, lasts: const Duration(hours: 1)),
        makeApi: door.makeApi,
      ),
    );
    await tester.pump();
    await fromAccountMenu(tester, 'sign-out');
    expect((door.signOuts, door.offered), (1, 1));
    expect(signInField, findsOneWidget);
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

      final certCookie = FakeDoor(offer: offers(['certificate'], certificate: true));
      session = null;
      await tester.pumpWidget(const SizedBox());
      await tester.pumpWidget(screen(certCookie, (s) => session = s, cookie: true));
      await tester.pumpAndSettle();
      await tester.tap(find.byKey(const ValueKey('sign-in-submit')));
      await tester.pumpAndSettle();
      expect(certCookie.certificates, [true]);
      expect(certCookie.tokens, [null, null]);
      expect(session!.signedIn, isTrue);

      final certFallback = FakeDoor(offer: offers(['certificate'], certificate: true), refusesCookie: true);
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
    final answer = Completer<void>();
    await tester.pumpWidget(
      opening(door, (base, make, refused) async {
        await answer.future;
        return resumeByCookie(base, make, refused);
      }, route: '/item/abc'),
    );
    for (var i = 0; i < 5; i++) {
      await tester.pump(const Duration(milliseconds: 100));
      expect(find.byType(SignInScreen), findsNothing);
      expect(find.byType(TextField), findsNothing, reason: 'nothing to type in while the node is asked');
      expect(find.text(strings.nodeUnreachable), findsNothing);
      expect(find.byType(ItemPage), findsNothing);
    }
    answer.complete();
    await tester.pump();
    expect(find.byType(SignInScreen), findsNothing);
    await tester.pumpAndSettle();
    expect(find.byType(ItemPage), findsOneWidget);
    expect(door.asked, containsAllInOrder(['account', 'item abc']));
    expect(door.offered, 0);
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
