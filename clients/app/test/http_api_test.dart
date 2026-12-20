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
      key: 'ck_test',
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
      key: 'bad',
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
      key: 'k',
      client: MockClient(
        (_) async => http.Response(jsonEncode({'error': 'gone'}), 404, headers: {'content-type': 'application/json'}),
      ),
    );
    await expectLater(api.item('x'), throwsA(isA<ApiRefusal>().having((r) => r.status, 'status', 404)));
  });

  test('a tile template keeps the places the map fills', () {
    final api = HttpAreytoApi(base: Uri.parse('http://node.test'), key: 'k');
    expect(api.tileTemplate('osm'), 'http://node.test/api/v1/tiles/osm/{z}/{x}/{y}');
  });
}
