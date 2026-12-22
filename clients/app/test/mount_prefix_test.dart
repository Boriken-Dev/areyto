import 'package:areyto_app/api/http_api.dart';
import 'package:areyto_app/api/wire.dart';
import 'package:areyto_app/node_address.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:http/testing.dart';

http.Response wire(Object? value) =>
    http.Response.bytes(dartToWire(value), 200, headers: {'content-type': wireMediaType});

void main() {
  test('the node is the document base without its slash, query or fragment', () {
    expect(nodeAt(Uri.parse('https://host/areyto/'))?.toString(), 'https://host/areyto');
    expect(nodeAt(Uri.parse('https://host/'))?.toString(), 'https://host');
    expect(nodeAt(Uri.parse('http://host:8650/a/b/?x=1#y'))?.toString(), 'http://host:8650/a/b');
    expect(nodeAt(Uri.parse('about:blank')), isNull);
    expect(nodeAt(null), isNull);
  });

  for (final base in ['https://host/areyto/', 'https://host/', 'https://host/areyto']) {
    test('no request leaves the prefix of $base', () async {
      final prefix = Uri.parse(base).path.replaceAll(RegExp(r'/+$'), '');
      final paths = <String>[];
      final api = HttpAreytoApi(
        base: nodeAt(Uri.parse(base))!,
        token: 'k',
        client: MockClient((request) async {
          paths.add(request.url.path);
          expect(request.url.host, 'host');
          return wire({
            'ticket': 't',
            'url': '/api/v1/items/x/stream?ticket=t',
            'seconds': 5,
            'art': {'url': '/api/v1/items/x/artwork/poster'},
          });
        }),
      );
      final ticket = await api.ticket('x');
      await api.libraries().catchError((_) => <Never>[]);
      await api.items(query: 'a');
      expect(paths, everyElement(startsWith('$prefix/api/v1/')));
      expect(paths.any((p) => p.contains('//')), isFalse);
      expect(ticket.url, '$prefix/api/v1/items/x/stream?ticket=t');
      expect(api.artworkUrl('x', 'poster'), startsWith('https://host$prefix/api/v1/'));
      expect(api.tileTemplate('osm'), startsWith('https://host$prefix/api/v1/tiles/osm/'));
    });
  }

  test('an answered address that is already absolute is left alone', () async {
    final api = HttpAreytoApi(
      base: Uri.parse('https://host/areyto'),
      token: 'k',
      client: MockClient((_) async => wire({'ticket': 't', 'url': 'https://cdn.test/api/v1/s', 'seconds': 1})),
    );
    expect((await api.ticket('x')).url, 'https://cdn.test/api/v1/s');
  });
}
