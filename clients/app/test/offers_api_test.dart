import 'dart:async';

import 'package:areyto_app/api/api.dart';
import 'package:areyto_app/api/http_api.dart';
import 'package:areyto_app/api/wire.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:http/testing.dart';

const String _type = 'application/vnd.example';

/// What the node answers of an item, its offer's address written without the prefix, as the node writes it.
http.Response _outputs() => http.Response.bytes(
  dartToWire({
    'offers': [
      {
        'provider': 'out',
        'key': 'a.1',
        'format': _type,
        'path': '/api/v1/items/x/content?format=application%2Fvnd.example&output=out%3Aa.1&unit=0',
        'units': 3,
        'beside': 'x.en.txt',
        'measures': {'language': 'en', 'forced': true},
      },
    ],
  }),
  200,
  headers: {'content-type': wireMediaType},
);

void main() {
  // A key or a sign-in goes as a bearer; a browser that signed in sends its cookie and no header of the app's.
  for (final token in ['k', null]) {
    final how = token == null ? 'the cookie' : 'a bearer';
    test('what accompanies an item is read where the node is mounted, by $how', () async {
      final seen = <http.BaseRequest>[];
      final api = HttpAreytoApi(
        base: Uri.parse('https://host/areyto'),
        token: token,
        client: MockClient((request) async {
          seen.add(request);
          return request.url.path.endsWith('/outputs') ? _outputs() : http.Response.bytes([1, 2, 3], 200);
        }),
      );

      final offer = (await api.outputs('x')).single;
      expect((offer.provider, offer.key, offer.units, offer.beside), ('out', 'a.1', 3, 'x.en.txt'));
      expect(offer.measures['language'], 'en');
      expect(await api.read(offer.path, accept: _type), [1, 2, 3]);

      expect(seen.map((r) => r.url.path), ['/areyto/api/v1/items/x/outputs', '/areyto/api/v1/items/x/content']);
      expect(seen.last.url.queryParameters, {'format': _type, 'output': 'out:a.1', 'unit': '0'});
      expect(seen.last.headers['Accept'], '$_type, $wireMediaType');
      for (final request in seen) {
        expect(request.headers['Authorization'], token == null ? isNull : 'Bearer k');
      }
    });
  }

  test('a busy node says when to ask again, and a sign-in that ended is told', () async {
    var status = 503;
    var ended = 0;
    final api = HttpAreytoApi(
      base: Uri.parse('https://host'),
      token: 'k',
      onUnauthorized: () => ended++,
      client: MockClient(
        (_) async => http.Response.bytes(
          dartToWire({'error': 'busy', 'code': 'busy'}),
          status,
          headers: {'content-type': wireMediaType, if (status == 503) 'retry-after': '2'},
        ),
      ),
    );

    await expectLater(
      api.read('/api/v1/items/x/content', accept: _type),
      throwsA(
        isA<ApiRefusal>()
            .having((r) => r.status, 'status', 503)
            .having((r) => r.code, 'code', 'busy')
            .having((r) => r.retryAfter, 'retryAfter', const Duration(seconds: 2)),
      ),
    );
    expect(ended, 0);
    status = 401;
    await expectLater(
      api.read('/api/v1/items/x/content', accept: _type),
      throwsA(isA<ApiRefusal>().having((r) => r.retryAfter, 'retryAfter', isNull)),
    );
    expect(ended, 1);
  });

  test('a read that is no longer wanted is cancelled', () async {
    final cancel = Completer<void>();
    final api = HttpAreytoApi(
      base: Uri.parse('https://host'),
      token: 'k',
      client: MockClient.streaming((request, body) async {
        await (request as http.Abortable).abortTrigger;
        throw http.RequestAbortedException(request.url);
      }),
    );
    final read = api.read('/api/v1/items/x/content', accept: _type, cancel: cancel.future);
    final refused = expectLater(read, throwsA(isA<ApiRefusal>().having((r) => r.status, 'status', 0)));
    cancel.complete();
    await refused;
  });
}
