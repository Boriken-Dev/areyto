import 'dart:convert';
import 'dart:io';
import 'dart:typed_data';

import 'package:areyto_app/api/http_api.dart' show wireMediaType;
import 'package:areyto_app/api/wire.dart';
import 'package:areyto_app/sign_in.dart';
import 'package:caney/sign_in.dart';
import 'package:flutter_test/flutter_test.dart';

/// A certificate sign-in as this client sends it, and what a real node behind a trusted proxy answers those bytes:
/// `crates/areyto-server/tests/sign_in_answers.rs` sends the request and writes the answers. This side writes the
/// request again with `AREYTO_WRITE_SIGN_IN_CASES=1`.
final File _file = File('test/certificate_sign_in.json');

Uint8List _bytes(String hex) =>
    Uint8List.fromList([for (var i = 0; i < hex.length; i += 2) int.parse(hex.substring(i, i + 2), radix: 16)]);

/// The request's lines with what differs by machine and version replaced, its headers in order.
List<String> _lines(String head) {
  final lines = head.trimRight().split('\r\n');
  final headers = [
    for (final line in lines.skip(1))
      switch (line.split(':').first.toLowerCase()) {
        'host' => 'host: node.test',
        'user-agent' => 'user-agent: Dart (dart:io)',
        _ => line,
      },
  ]..sort();
  return [lines.first, ...headers];
}

void main() {
  test('what the client sends is what the node was tried with, and the node\'s answers are read', () async {
    final kept = _file.existsSync()
        ? jsonDecode(_file.readAsStringSync()) as Map<String, Object?>
        : <String, Object?>{};
    final answers = ((kept['answers'] ?? const <Object>[]) as List).cast<Map<String, Object?>>();
    final server = await ServerSocket.bind(InternetAddress.loopbackIPv4, 0);
    addTearDown(server.close);
    late String asked;
    var status = 200;
    var body = dartToWire({'kind': 'done'});
    server.listen((socket) {
      final seen = StringBuffer();
      var answered = false;
      socket.listen((bytes) async {
        seen.write(latin1.decode(bytes));
        if (answered || !'$seen'.contains('\r\n\r\n')) return;
        answered = true;
        asked = '$seen';
        socket.write(
          'HTTP/1.1 $status Answered\r\nContent-Type: $wireMediaType\r\n'
          'Content-Length: ${body.length}\r\nConnection: close\r\n\r\n',
        );
        socket.add(body);
        await socket.close();
      }, onError: (Object _) {});
    });
    NodeSignInBackend backend() => NodeSignInBackend(
      base: Uri.parse('http://127.0.0.1:${server.port}'),
      makeApi: httpApi,
      onUnauthorized: () => fail('nobody was signed in'),
      cookie: false,
    );

    await backend().flow.certificate();
    final request = _lines(asked);
    if (Platform.environment['AREYTO_WRITE_SIGN_IN_CASES'] == '1') {
      final text = const JsonEncoder.withIndent('  ').convert({'answers': answers, 'request': request});
      _file.writeAsStringSync('$text\n');
      return;
    }
    expect(request, kept['request']);

    final read = <Object?, (SignInAnswer, NodeSession?)>{};
    for (final answer in answers) {
      (status, body) = (answer['status']! as int, _bytes(answer['wire']! as String));
      final by = backend();
      read[answer['name']] = (await by.flow.certificate(), by.session);
    }
    expect(read.keys, ['accepted', 'missing', 'expired']);
    final (accepted, session) = read['accepted']!;
    expect(accepted, isA<SignInDone>());
    expect((session!.name, session.lasts, session.signedIn), ('ana', const Duration(minutes: 30), true));
    expect(session.api.headers, {'Authorization': 'Bearer token-of-a-certificate'});
    for (final (name, reason) in [('missing', 'no_certificate'), ('expired', 'certificate_expired')]) {
      final (answer, session) = read[name]!;
      expect(answer, isA<SignInDenied>().having((d) => d.reason, 'reason', reason), reason: name);
      expect(session, isNull);
    }
  });
}
