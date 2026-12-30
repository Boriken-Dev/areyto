import 'dart:convert';
import 'dart:io';

import 'package:areyto_app/api/http_api.dart' show wireMediaType;
import 'package:areyto_app/api/wire.dart';
import 'package:areyto_app/sign_in.dart';
import 'package:caney/sign_in.dart';
import 'package:flutter_test/flutter_test.dart';

/// The answers coqui-access writes from its own types, which every host and every client of it reads.
List<Map<String, Object?>> _cases() {
  final config = File('.dart_tool/package_config.json').absolute;
  final packages = (jsonDecode(config.readAsStringSync()) as Map)['packages'] as List;
  final root = packages.cast<Map<String, Object?>>().singleWhere((p) => p['name'] == 'coqui_access')['rootUri']!;
  final folder = config.uri.resolve('$root/');
  final cases = jsonDecode(File.fromUri(folder.resolve('test/sign_in_cases.json')).readAsStringSync()) as Map;
  return (cases['answers'] as List).cast<Map<String, Object?>>();
}

void _expectOffer(SignInOffer offer, Map<String, Object?> sent, String name) {
  final seconds = sent['ends_in_s'] as int?;
  expect(offer.methods, sent['methods'], reason: name);
  expect(offer.next, sent['next'], reason: name);
  expect(offer.endsIn, seconds == null ? null : Duration(seconds: seconds), reason: name);
  expect(offer.setup?.name, sent['setup'], reason: name);
  expect(offer.certificate, sent['certificate'], reason: name);
}

void _expectRefused(Object? answer, Map<String, Object?> sent, String name) {
  final seconds = sent['again_in_s'] as int?;
  if (seconds != null) {
    expect(
      answer,
      isA<SignInHeld>().having((h) => (h.seconds, h.reason), 'wait', (seconds, sent['reason'])),
      reason: name,
    );
  } else {
    expect(answer, isA<SignInDenied>().having((d) => d.reason, 'reason', sent['reason']), reason: name);
  }
}

void main() {
  test('every answer the library writes is read from a server, to the first question and to a try', () async {
    final server = await HttpServer.bind(InternetAddress.loopbackIPv4, 0);
    addTearDown(() => server.close(force: true));
    late Map<String, Object?> sent;
    server.listen((request) async {
      await request.drain<void>();
      request.response.statusCode = sent['kind'] == 'refused' ? 401 : 200;
      request.response.headers.set('content-type', wireMediaType);
      request.response.add(dartToWire(sent));
      await request.response.close();
    });

    final cases = _cases();
    expect(cases.length, greaterThan(20));
    final kinds = <Object?>{};
    for (final c in cases) {
      final name = c['name']! as String;
      sent = c['reply']! as Map<String, Object?>;
      kinds.add(sent['kind']);
      NodeSignInBackend backend() => NodeSignInBackend(
        base: Uri.parse('http://127.0.0.1:${server.port}'),
        makeApi: httpApi,
        onUnauthorized: () => fail('nobody was signed in: $name'),
        cookie: false,
      );

      final asked = backend(), tried = backend(), shown = backend();
      final Object? first = await asked.flow.offer().then<Object?>((offer) => offer, onError: (Object why) => why);
      final password = await tried.flow.password('ana', 'secret');
      final certificate = await shown.flow.certificate();
      switch (sent['kind']) {
        case 'done':
          expect(first, isNull, reason: name);
          expect(asked.session, isNotNull, reason: name);
          for (final (answer, by) in [(password, tried), (certificate, shown)]) {
            expect(answer, isA<SignInDone>(), reason: name);
            expect(by.session, isNotNull, reason: name);
          }
        case 'more':
          _expectOffer(first! as SignInOffer, sent, name);
          _expectOffer((password as SignInMore).offer, sent, name);
          _expectOffer((certificate as SignInMore).offer, sent, name);
        case 'refused':
          _expectRefused(first, sent, name);
          _expectRefused(password, sent, name);
          _expectRefused(certificate, sent, name);
          expect((asked.session, tried.session, shown.session), (null, null, null), reason: name);
      }
    }
    expect(kinds, {'done', 'more', 'refused'});
  });
}
