import 'dart:convert';

import 'package:areyto_app/api/api.dart';
import 'package:areyto_app/api/http_api.dart';
import 'package:areyto_app/api/wire.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:http/testing.dart';

http.Response wire(Object? value, {int status = 200}) =>
    http.Response.bytes(dartToWire(value), status, headers: {'content-type': wireMediaType});

void main() {
  test('asks for the wire encoding with the key, and reads a page of items from it', () async {
    late http.Request seen;
    final api = HttpAreytoApi(
      base: Uri.parse('http://node.test:8650'),
      token: 'ck_test',
      client: MockClient((request) async {
        seen = request;
        return wire({
          'total': 1,
          'items': [
            {
              'id': 'lib:src:a',
              'ref': 'bGliOnNyYzph',
              'content_type': 'kit',
              'item_kind': 'tall',
              'title': 'First',
              'shape': {
                'temporality': 'static',
                'structure': 'sequence',
                'sequence': {'unit': 'page', 'count': 3, 'direction': 'rtl', 'spreads': 'pairs'},
              },
              'icon': {'symbol': 'book'},
            },
          ],
          'counts': [
            {'facet': 'year', 'value': '1999', 'count': 1},
          ],
          'views': ['list', 'card', 'timeline'],
        });
      }),
    );

    final page = await api.items(query: 'year:1999', limit: 50);

    expect(seen.method, 'GET');
    expect(seen.url.path, '/api/v1/items');
    expect(seen.url.queryParameters, {'q': 'year:1999', 'offset': '0', 'limit': '50'});
    expect(seen.headers['Accept'], wireMediaType);
    expect(seen.headers['Authorization'], 'Bearer ck_test');
    expect(page.total, 1);
    expect(page.views, ['list', 'card', 'timeline']);
    final first = page.items.single;
    expect(first.title, 'First');
    expect(first.shape.sequence!.direction, 'rtl');
    expect(first.shape.sequence!.count, 3);
    expect(first.icon.symbol, 'book');
    expect(page.counts.single.count, 1);
  });

  test('a refusal carries the node\'s words and code', () async {
    final api = HttpAreytoApi(
      base: Uri.parse('http://node.test'),
      token: 'bad',
      client: MockClient((_) async => wire({'error': 'no such key', 'code': 'unauthorized'}, status: 401)),
    );
    await expectLater(
      api.libraries(),
      throwsA(
        isA<ApiRefusal>()
            .having((r) => r.unauthorized, 'unauthorized', true)
            .having((r) => r.code, 'code', 'unauthorized'),
      ),
    );
  });

  test('a refusal in JSON from a byte route still refuses, by its status', () async {
    final api = HttpAreytoApi(
      base: Uri.parse('http://node.test'),
      token: 'k',
      client: MockClient(
        (_) async => http.Response(jsonEncode({'error': 'gone'}), 404, headers: {'content-type': 'application/json'}),
      ),
    );
    await expectLater(api.item('x'), throwsA(isA<ApiRefusal>().having((r) => r.status, 'status', 404)));
  });

  test('signing in posts the name and password in the wire encoding, with no bearer, for a token', () async {
    late http.Request seen;
    final answer = await signInWithPassword(
      Uri.parse('http://node.test'),
      'ana',
      'secret',
      client: MockClient((request) async {
        seen = request;
        return wire({
          'token': 'tok',
          'seconds': 43200,
          'name': 'ana',
          'rights': ['list', 'view', 'play'],
        });
      }),
    );
    expect(seen.method, 'POST');
    expect(seen.url.path, '/api/v1/sign-in');
    expect(seen.headers.containsKey('Authorization'), isFalse);
    expect(seen.headers['Content-Type'], wireMediaType);
    expect(wireToDart(seen.bodyBytes), {'name': 'ana', 'password': 'secret'});
    expect(answer.token, 'tok');
    expect(answer.seconds, 43200);
    expect(answer.rights, ['list', 'view', 'play']);
  });

  test('a refused sign-in is a 401 refusal', () async {
    await expectLater(
      signInWithPassword(
        Uri.parse('http://node.test'),
        'ana',
        'wrong',
        client: MockClient((_) async => wire({'error': 'not signed in', 'code': 'unauthorized'}, status: 401)),
      ),
      throwsA(isA<ApiRefusal>().having((r) => r.unauthorized, 'unauthorized', true)),
    );
  });

  test('signing out deletes the sign-in with its token as the bearer', () async {
    late http.Request seen;
    final api = HttpAreytoApi(
      base: Uri.parse('http://node.test'),
      token: 'tok',
      client: MockClient((request) async {
        seen = request;
        return http.Response('', 204);
      }),
    );
    await api.signOut();
    expect(seen.method, 'DELETE');
    expect(seen.url.path, '/api/v1/sign-in');
    expect(seen.headers['Authorization'], 'Bearer tok');
  });

  test('a 401 on any route tells the app the token is no longer taken', () async {
    var told = 0;
    final api = HttpAreytoApi(
      base: Uri.parse('http://node.test'),
      token: 'old',
      onUnauthorized: () => told++,
      client: MockClient((_) async => wire({'error': 'expired', 'code': 'unauthorized'}, status: 401)),
    );
    await expectLater(api.items(), throwsA(isA<ApiRefusal>()));
    expect(told, 1);
  });

  test('a tile template keeps the places the map fills', () {
    final api = HttpAreytoApi(base: Uri.parse('http://node.test'), token: 'k');
    expect(api.tileTemplate('osm'), 'http://node.test/api/v1/tiles/osm/{z}/{x}/{y}');
  });
}
