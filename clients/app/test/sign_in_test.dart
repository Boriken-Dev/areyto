import 'package:areyto_app/api/api.dart';
import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/app.dart';
import 'package:areyto_app/sign_in.dart';
import 'package:areyto_app/strings.dart';
import 'package:caney/sign_in.dart' hide SignInAnswer;
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/fake_api.dart';

final Uri node = Uri.parse('http://node.test:8650');

/// A node's sign-in as the screen reaches it: what it was asked, and the answer or refusal it gives.
class FakeDoor {
  FakeDoor({this.answer = const SignInAnswer(token: 'tok', seconds: 3600, name: 'ana'), this.refusal});

  final SignInAnswer answer;
  final ApiRefusal? refusal;
  final List<(String, String)> passwords = [];
  final List<String?> tokens = [];
  final List<bool> cookies = [];
  final FakeApi api = FakeApi();

  Future<SignInAnswer> signIn(Uri base, String name, String password, {bool cookie = false}) async {
    passwords.add((name, password));
    cookies.add(cookie);
    if (refusal != null) throw refusal!;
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

Widget screen(FakeDoor door, ValueChanged<NodeSession> onSignedIn) => MaterialApp(
  home: NodeSignIn(node: node, signIn: door.signIn, makeApi: door.makeApi, onSignedIn: onSignedIn),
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

  testWidgets('a sign-in that lapses asks for sign-in again, at the same node', (tester) async {
    final api = FakeApi();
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
    await tester.tap(find.byTooltip(strings.signOut));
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
    await tester.tap(find.byTooltip(strings.signOut));
    await tester.pump();
    expect(keyed.asked, isNot(contains('sign-out')));
    expect(find.byType(SignInScreen), findsOneWidget);
  });
}
