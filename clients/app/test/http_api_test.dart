import 'dart:async';
import 'dart:convert';
import 'dart:typed_data';

import 'package:areyto_app/api/api.dart';
import 'package:areyto_app/api/http_api.dart';
import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/api/wire.dart';
import 'package:caney_access/caney_access.dart' show SignInCall, SignInRequest;
import 'package:flutter_test/flutter_test.dart';
import 'package:http/http.dart' as http;
import 'package:http/testing.dart';

http.Response wire(Object? value, {int status = 200}) =>
    http.Response.bytes(dartToWire(value), status, headers: {'content-type': wireMediaType});

const SignInRequest _password = SignInRequest(SignInCall.password, {'name': 'ana', 'password': 'secret'});
final _waitForReply = Completer<void>().future;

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

    final page = await api.items(query: 'year:1999', limit: 50, counts: true);

    expect(seen.method, 'GET');
    expect(seen.url.path, '/api/v1/items');
    expect(seen.url.queryParameters, {'q': 'year:1999', 'offset': '0', 'limit': '50', 'counts': 'true'});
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

  test('a device is sent an item to stand paused, told what to do, and its sessions read', () async {
    final seen = <http.Request>[];
    final api = HttpAreytoApi(
      base: Uri.parse('http://node.test'),
      token: 'ck_test',
      client: MockClient((request) async {
        seen.add(request);
        return switch (request.url.path) {
          '/api/v1/items/v/play' => wire({'session': 's1'}, status: 201),
          '/api/v1/sessions' => wire({
            'sessions': [
              {
                'session': 's1',
                'item': 'v',
                'target': 'cast',
                'destination': {
                  'id': 'living',
                  'name': 'Living room',
                  'kind': 'receiver',
                  'detail': {'model': 'Box 2', 'shape': 'screen', 'busy_with': 'another app'},
                },
                'yours': true,
                'state': {
                  'state': 'paused',
                  'position_ms': 600000,
                  'duration_ms': null,
                  'volume': 500,
                  'muted': true,
                  'can': ['play', 'seek'],
                  'tracks': [
                    {'id': '2', 'kind': 'text', 'language': 'es', 'title': null, 'chosen': true},
                  ],
                },
                'age_ms': 1500,
              },
            ],
          }),
          _ => http.Response('', 204),
        };
      }),
    );

    final made = await api.play(
      'v',
      target: 'cast',
      destination: 'living',
      start: const Duration(minutes: 10),
      paused: true,
    );
    final held = (await api.sessions()).single;
    await api.command(made, 'seek', 630000);
    await api.command(made, 'pause');

    expect(made, 's1');
    expect(wireToDart(seen[0].bodyBytes), {
      'target': 'cast',
      'destination': 'living',
      'options': <String, Object?>{},
      'start': {'ms': 600000},
      'paused': true,
    });
    expect((seen[2].method, seen[2].url.path), ('POST', '/api/v1/sessions/s1/commands'));
    expect(wireToDart(seen[2].bodyBytes), {'name': 'seek', 'value': 630000});
    expect(wireToDart(seen[3].bodyBytes), {'name': 'pause'});
    expect((held.yours, held.over, held.age), (true, false, const Duration(milliseconds: 1500)));
    final to = held.destination;
    expect((to.id, to.name, to.model, to.shape, to.inUse), ('living', 'Living room', 'Box 2', 'screen', true));
    final state = held.state!;
    expect(
      (state.state, state.positionMs, state.durationMs, state.volume, state.muted),
      ('paused', 600000, null, 500, true),
    );
    expect(state.can, ['play', 'seek']);
    expect((state.tracks.single.kind, state.tracks.single.language, state.tracks.single.chosen), ('text', 'es', true));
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

  test('signing in posts the name and password in the wire encoding, with no bearer', () async {
    late http.Request seen;
    final done = {
      'kind': 'done',
      'data': {'token': 'tok', 'seconds': 43200, 'name': 'ana'},
    };
    final (status, answer) = await HttpAreytoApi(
      base: Uri.parse('http://node.test'),
      token: 'ck_other',
      client: MockClient((request) async {
        seen = request;
        return wire(done);
      }),
    ).signIn(_password, givenUp: _waitForReply);
    expect(seen.method, 'POST');
    expect(seen.url.path, '/api/v1/sign-in');
    expect(seen.headers.containsKey('Authorization'), isFalse);
    expect(seen.headers['Content-Type'], wireMediaType);
    expect(seen.headers['Accept'], wireMediaType);
    expect(wireToDart(seen.bodyBytes), {'name': 'ana', 'password': 'secret'});
    expect(status, 200);
    expect(answer, done);
  });

  test('a refused sign-in is an answer like any other, whatever its status', () async {
    for (final status in [401, 403, 429, 503]) {
      final refused = {'kind': 'refused', 'reason': 'failed', 'ended': false};
      var told = 0;
      final api = HttpAreytoApi(
        base: Uri.parse('http://node.test'),
        token: null,
        client: MockClient((_) async => wire(refused, status: status)),
        onUnauthorized: () => told++,
      );
      final (answered, answer) = await api.signIn(_password, givenUp: _waitForReply);
      expect(answered, status);
      expect(answer, refused);
      expect(told, 0, reason: 'no sign-in ended');
    }
  });

  test('a sign-in with no response throws, and a response without wire data keeps its status', () async {
    final offline = HttpAreytoApi(
      base: Uri.parse('http://node.test'),
      token: null,
      client: MockClient((_) async => throw http.ClientException('connection refused')),
    );
    await expectLater(offline.signIn(_password, givenUp: _waitForReply), throwsA(isA<ApiRefusal>()));
    for (final response in [
      http.Response('<!doctype html>', 200, headers: {'content-type': 'text/html'}),
      http.Response('', 502),
    ]) {
      final api = HttpAreytoApi(
        base: Uri.parse('http://node.test'),
        token: null,
        client: MockClient((_) async => response),
      );
      expect(await api.signIn(_password, givenUp: _waitForReply), (response.statusCode, null));
    }
  });

  test('giving up a sign-in aborts the request', () async {
    const calls = [_password, SignInRequest(SignInCall.certificate, {}), SignInRequest(SignInCall.offer, {})];
    for (final call in calls) {
      var ended = false;
      final giveUp = Completer<void>();
      final api = HttpAreytoApi(
        base: Uri.parse('http://node.test'),
        token: null,
        client: MockClient.streaming((request, _) async {
          await (request as http.Abortable).abortTrigger!;
          ended = true;
          throw http.RequestAbortedException();
        }),
      );
      final response = api.signIn(call, givenUp: giveUp.future, cookie: true);
      final refused = expectLater(response, throwsA(isA<ApiRefusal>().having((r) => r.status, 'status', 0)));
      expect(ended, isFalse);
      giveUp.complete();
      await refused;
      expect(ended, isTrue, reason: '${call.call}: the request itself');
    }
  });

  testWidgets('a sign-in answered in time is not ended after it', (tester) async {
    var ended = false;
    final api = HttpAreytoApi(
      base: Uri.parse('http://node.test'),
      token: null,
      client: MockClient.streaming((request, _) async {
        (request as http.Abortable).abortTrigger!.then((_) => ended = true);
        final answer = dartToWire({'kind': 'done'});
        return http.StreamedResponse(Stream.value(answer), 200, headers: {'content-type': wireMediaType});
      }),
    );
    expect((await api.signIn(_password, givenUp: _waitForReply)).$1, 200);
    await tester.pump(const Duration(minutes: 5));
    expect(ended, isFalse);
  });

  test('a sign-out given up on ends its request', () async {
    for (final everywhere in [false, true]) {
      var ended = false;
      final over = Completer<void>();
      final api = HttpAreytoApi(
        base: Uri.parse('http://node.test'),
        token: null,
        client: MockClient.streaming((request, _) async {
          await (request as http.Abortable).abortTrigger;
          ended = true;
          throw http.RequestAbortedException(request.url);
        }),
      );
      final signingOut = api.signOut(everywhere: everywhere, cancel: over.future);
      over.complete();
      await expectLater(signingOut, throwsA(isA<ApiRefusal>()));
      expect(ended, isTrue);
    }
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

  test('a page\'s items carry their list values and the person\'s state', () async {
    final api = HttpAreytoApi(
      base: Uri.parse('http://node.test'),
      token: 'k',
      client: MockClient(
        (_) async => wire({
          'total': 2,
          'items': [
            {
              'id': 'lib:src:a',
              'ref': 'a',
              'content_type': 'kit',
              'item_kind': 'tall',
              'shape': {'temporality': 'recorded', 'structure': 'stream'},
              'values': [
                {'facet': 'year', 'value': 1999, 'source': 'provider:kit'},
                {'facet': 'maker', 'value': 'North', 'source': 'person:1'},
              ],
              'state': {
                'person': 'person:1',
                'item': 'lib:src:a',
                'position_ms': 15000,
                'played': 2,
                'last_played': '2026-12-20T10:00:00Z',
                'favourite': true,
                'rating': 4,
                'hidden': false,
              },
            },
            {
              'id': 'lib:src:b',
              'ref': 'b',
              'content_type': 'kit',
              'item_kind': 'even',
              'shape': {'temporality': 'static', 'structure': 'single'},
              'values': <Object?>[],
              'state': null,
            },
          ],
          'counts': <Object?>[],
          'views': ['card'],
        }),
      ),
    );
    final page = await api.items();
    final a = page.items.first;
    expect(a.valueOf('year'), '1999');
    expect(a.valueOf('maker'), 'North');
    expect(a.state!.positionMs, 15000);
    expect(a.state!.played, 2);
    expect(a.state!.favourite, isTrue);
    expect(a.state!.rating, 4);
    expect(a.state!.lastPlayed, '2026-12-20T10:00:00Z');
    expect(page.items.last.state, isNull);
    expect(page.items.last.values, isEmpty);
  });

  test('the types answer gives card shapes, list columns and facet titles', () async {
    late http.Request seen;
    final api = HttpAreytoApi(
      base: Uri.parse('http://node.test'),
      token: 'k',
      client: MockClient((request) async {
        seen = request;
        return wire({
          'types': [
            {
              'id': 'kit',
              'title': 'Kit',
              'icon': {'symbol': 'table'},
              'item_kinds': [
                {
                  'id': 'tall',
                  'title': 'Tall',
                  'card': 'poster',
                  'shape': {'temporality': 'static', 'structure': 'single'},
                  'list_columns': ['year', 'maker'],
                  'detail': ['year'],
                  'selectors': <Object?>[],
                },
              ],
              'facets': [
                {'id': 'year', 'title': 'Year', 'value': 'number', 'multi': false, 'hierarchical': false},
                {'id': 'layer', 'title': 'Layer', 'value': 'term', 'hierarchical': true},
              ],
              'vocabularies': <Object?>[],
              'formats': ['x/kit'],
              'name_hints': <Object?>[],
              'records': <Object?>[],
            },
          ],
        });
      }),
    );
    final catalog = await api.catalog();
    expect(seen.url.path, '/api/v1/types');
    final kind = catalog.kindOf(
      const Item(
        ref: 'a',
        id: 'x',
        contentType: 'kit',
        itemKind: 'tall',
        shape: Shape(temporality: 'static', structure: 'single'),
      ),
    );
    expect(kind!.card, 'poster');
    expect(kind.listColumns, ['year', 'maker']);
    expect(catalog.facetTitle('year'), 'Year');
    expect(catalog.hierarchical('layer'), isTrue);
  });

  test('a session\'s rows are asked from an offset and come as maps', () async {
    late http.Request seen;
    final api = HttpAreytoApi(
      base: Uri.parse('http://node.test'),
      token: 'k',
      client: MockClient((request) async {
        seen = request;
        return wire({
          'offset': 100,
          'rows': [
            {'n': 100, 'from': 'h1'},
            {'n': 101, 'from': 'h2', 'note': 'x'},
          ],
        });
      }),
    );
    final rows = await api.rows('s1', offset: 100, count: 100);
    expect(seen.url.path, '/api/v1/sessions/s1/rows');
    expect(seen.url.queryParameters, {'offset': '100', 'count': '100'});
    expect(rows, [
      {'n': 100, 'from': 'h1'},
      {'n': 101, 'from': 'h2', 'note': 'x'},
    ]);
  });

  test('a session\'s page comes as bgrx bytes at the size asked', () async {
    late http.Request seen;
    final api = HttpAreytoApi(
      base: Uri.parse('http://node.test'),
      token: 'k',
      client: MockClient((request) async {
        seen = request;
        return wire({
          'unit': 2,
          'width': 2,
          'height': 1,
          'format': 'bgrx',
          'pixels': Uint8List.fromList([1, 2, 3, 0, 4, 5, 6, 0]),
        });
      }),
    );
    final page = await api.page('s1', 2, width: 2, height: 1);
    expect(seen.url.path, '/api/v1/sessions/s1/pages/2');
    expect(seen.url.queryParameters, {'width': '2', 'height': '1'});
    expect((page.unit, page.width, page.height, page.format), (2, 2, 1, 'bgrx'));
    expect(page.pixels, [1, 2, 3, 0, 4, 5, 6, 0]);
  });

  test('a place is written alone, and the state read, each on its route', () async {
    final seen = <http.Request>[];
    final api = HttpAreytoApi(
      base: Uri.parse('http://node.test'),
      token: 'k',
      client: MockClient((request) async {
        seen.add(request);
        return wire({'person': 'person:1', 'item': 'lib:src:a', 'played': 2, 'favourite': true});
      }),
    );
    expect((await api.state('a')).favourite, isTrue);
    expect((await api.putPlace('a', unit: 7)).played, 2);
    await api.putPlace('a', finished: true);
    expect(
      [for (final r in seen) (r.method, r.url.path)],
      [
        ('GET', '/api/v1/items/a/state'),
        ('PUT', '/api/v1/items/a/state/place'),
        ('PUT', '/api/v1/items/a/state/place'),
      ],
    );
    expect(wireToDart(seen[1].bodyBytes), {'unit': 7, 'finished': false});
    expect(wireToDart(seen[2].bodyBytes), {'finished': true});
  });

  test('stopping a session deletes it', () async {
    late http.Request seen;
    final api = HttpAreytoApi(
      base: Uri.parse('http://node.test'),
      token: 'k',
      client: MockClient((request) async {
        seen = request;
        return http.Response('', 204);
      }),
    );
    await api.stop('s1');
    expect((seen.method, seen.url.path), ('DELETE', '/api/v1/sessions/s1'));
  });

  test('a tile template keeps the places the map fills', () {
    final api = HttpAreytoApi(base: Uri.parse('http://node.test'), token: 'k');
    expect(api.tileTemplate('osm'), 'http://node.test/api/v1/tiles/osm/{z}/{x}/{y}');
  });

  test('an item says which pictures it has, and its page its chapters in order', () async {
    final api = HttpAreytoApi(
      base: Uri.parse('http://node.test'),
      token: 'ck_test',
      client: MockClient(
        (request) async => wire({
          'item': {
            'id': 'lib:src:w',
            'ref': 'w',
            'content_type': 'kit',
            'item_kind': 'broad',
            'shape': {'temporality': 'recorded', 'structure': 'stream'},
            'art': ['backdrop', 'poster'],
          },
          'values': <Object?>[],
          'parts': <Object?>[],
          'chapters': [
            {
              'title': 'Opening',
              'selector': {'kind': 'time', 'value': '0-600000'},
            },
            {
              'title': 'Rest',
              'selector': {'kind': 'time', 'value': '600000-'},
            },
          ],
        }),
      ),
    );

    final detail = await api.item('w');

    expect(detail.item.art, ['backdrop', 'poster']);
    expect(detail.item.artIn(const ['thumb', 'poster']), 'poster');
    expect(detail.chapters.map((c) => c.title), ['Opening', 'Rest']);
    expect(detail.chapters[1].selector.start, const Duration(minutes: 10));
    expect(detail.chapters[1].selector.end, isNull);
  });

  test('an item with no pictures and a page with no chapters read as empty', () {
    final detail = ItemDetail.of({
      'item': {'id': 'x', 'ref': 'x', 'content_type': 'kit', 'item_kind': 'even'},
    });
    expect(detail.item.art, isEmpty);
    expect(detail.chapters, isEmpty);
  });

  test('an entry is made from a run of chapters by posting its title, first and last', () async {
    late http.Request seen;
    final api = HttpAreytoApi(
      base: Uri.parse('http://node.test'),
      token: 'ck_test',
      client: MockClient((request) async {
        seen = request;
        return wire({
          'id': 'lib:src:w:part',
          'ref': 'wp',
          'content_type': 'kit',
          'item_kind': 'broad',
          'title': 'Best bit',
          'shape': {'temporality': 'recorded', 'structure': 'stream'},
        }, status: 201);
      }),
    );

    final made = await api.makePart('w', title: 'Best bit', first: 1, last: 2);

    expect(seen.method, 'POST');
    expect(seen.url.path, '/api/v1/items/w/parts');
    expect(wireToDart(seen.bodyBytes), {'title': 'Best bit', 'first': 1, 'last': 2});
    expect(made.ref, 'wp');
    expect(made.title, 'Best bit');
  });

  test('a playback says what the client plays and what was picked, and reads the choices', () async {
    late http.Request seen;
    final api = HttpAreytoApi(
      base: Uri.parse('http://node.test'),
      token: 'ck_test',
      client: MockClient((request) async {
        seen = request;
        return wire({
          'item': {
            'structure': 'stream',
            'tracks': [
              {
                'kind': 'video',
                'codec': 'h264',
                'detail': {'height': 1080},
              },
              {
                'kind': 'audio',
                'codec': 'ac3',
                'detail': {'language': 'es', 'channels': 6, 'default': true},
              },
            ],
          },
          'choices': [
            {'how': 'original', 'format': 'x/a', 'takes': false, 'url': 'http://node.test/a', 'seek': 'range'},
            {
              'how': 'converted',
              'format': 'x/b',
              'takes': true,
              'url': 'http://node.test/b',
              'seek': 'time',
              'changes': ['sound converted'],
            },
          ],
        });
      }),
    );
    final answer = await api.playback('v', const PlaybackAsk(takes: ['x/b'], sound: 1, maxHeight: 720));
    expect((seen.method, seen.url.path), ('POST', '/api/v1/items/v/playback'));
    expect(wireToDart(seen.bodyBytes), {
      'takes': [
        {'format': 'x/b'},
      ],
      'limits': {'max_height': 720},
      'tracks': {'sound': 1},
    });
    expect(answer.height, 1080);
    expect(answer.sounds.single.channels, 6);
    expect(answer.sounds.single.isDefault, isTrue);
    expect(answer.original!.takes, isFalse);
    expect(answer.choices[1].changes, ['sound converted']);

    await api.playback('v', const PlaybackAsk(takes: ['x/b']));
    expect(wireToDart(seen.bodyBytes), {
      'takes': [
        {'format': 'x/b'},
      ],
    }, reason: 'nothing picked, nothing said');
  });

  test('making an entry without the right is a 403 refusal', () async {
    final api = HttpAreytoApi(
      base: Uri.parse('http://node.test'),
      token: 'ck_test',
      client: MockClient((request) async => wire({'error': 'not allowed', 'code': 'forbidden'}, status: 403)),
    );
    expect(
      () => api.makePart('w', title: 'x', first: 0, last: 0),
      throwsA(isA<ApiRefusal>().having((e) => e.status, 'status', 403)),
    );
  });

  test('a picture\'s address names the item, the role and the size', () {
    final api = HttpAreytoApi(base: Uri.parse('http://node.test:8650/base'), token: 'ck_test');
    expect(
      api.artworkUrl('bGli', 'poster', edge: 256),
      'http://node.test:8650/base/api/v1/items/bGli/artwork/poster?edge=256',
    );
    expect(
      api.chapterArtUrl('bGli', 3),
      'http://node.test:8650/base/api/v1/items/bGli/artwork/thumb?chapter=3&edge=512',
    );
  });

  test('chapters are asked their pictures by their place, where the node says they have some', () {
    Map<String, Object?> answer({required bool art}) => {
      'item': {'ref': 'w'},
      'chapters': [
        {'title': 'One'},
        {'title': 'Two'},
      ],
      'chapter_art': art,
    };
    expect(ItemDetail.of(answer(art: true)).chapters.map((c) => c.art), [0, 1]);
    expect(ItemDetail.of(answer(art: false)).chapters.map((c) => c.art), [null, null]);
  });

  test('what an item is given in is asked by its address, and a refusal says why nothing fits', () async {
    late http.Request seen;
    final api = HttpAreytoApi(
      base: Uri.parse('http://node.test:8650/base'),
      token: 'ck_test',
      client: MockClient((request) async {
        seen = request;
        return wire({
          'error': 'nothing fits',
          'code': 'not_acceptable',
          'why': ['no converter'],
        }, status: 406);
      }),
    );
    expect(api.contentUrl('bGli'), 'http://node.test:8650/base/api/v1/items/bGli/content');
    final address = api.contentUrl('bGli', maxEdge: 2048);
    final refused = isA<ApiRefusal>().having((e) => e.status, 'status', 406).having((e) => e.why, 'why', [
      'no converter',
    ]);
    await expectLater(api.read(address, accept: 'a/b'), throwsA(refused));
    expect('${seen.url}', 'http://node.test:8650/base/api/v1/items/bGli/content?limit.max_edge=2048');
  });

  test('a page signed in by the browser\'s cookie sends no bearer, and the browser its cookie', () async {
    final seen = <http.Request>[];
    final api = HttpAreytoApi(
      base: Uri.parse('http://node.test/base'),
      token: null,
      client: MockClient((request) async {
        seen.add(request);
        return request.url.path.endsWith('/account')
            ? wire({
                'name': 'ana',
                'rights': ['view'],
                'by': 'password',
                'seconds': 41000,
              })
            : http.Response('', 204);
      }),
    );
    expect(api.headers, isEmpty, reason: 'pictures and players carry nothing either');
    final account = await api.account();
    expect(seen.last.method, 'GET');
    expect(seen.last.url.path, '/base/api/v1/account');
    expect(seen.last.headers.containsKey('Authorization'), isFalse);
    expect((account.name, account.by, account.seconds, account.signedIn), ('ana', 'password', 41000, true));

    await api.signOut();
    expect((seen.last.method, seen.last.url.path), ('DELETE', '/base/api/v1/sign-in'));
    await api.signOut(everywhere: true);
    expect((seen.last.method, seen.last.url.path), ('POST', '/base/api/v1/sign-out'));
    expect(seen.last.url.queryParameters, {'everywhere': 'true'});
  });

  test('the account\'s sign-ins are listed, one ended by its id, and all but this one at once', () async {
    final seen = <http.Request>[];
    final api = HttpAreytoApi(
      base: Uri.parse('http://node.test/base'),
      token: null,
      client: MockClient((request) async {
        seen.add(request);
        return request.method == 'GET'
            ? wire({
                'sessions': [
                  {
                    'id': 's/1',
                    'device': 'Chrome on Windows',
                    'made_from': '192.0.2.1',
                    'used_from': null,
                    'made_unix': 1700000000,
                    'used_unix': 1700000600,
                    'by': 'certificate',
                    'ends_unix': 1702592600,
                    'current': true,
                  },
                  {
                    'id': 's2',
                    'device': 'Firefox',
                    'made_unix': 1600000000,
                    'used_unix': 1600000000,
                    'by': 'password',
                    'ends_unix': null,
                    'current': false,
                  },
                ],
              })
            : http.Response('', 204);
      }),
    );
    final [here, other] = await api.signIns();
    expect((seen.last.method, seen.last.url.path), ('GET', '/base/api/v1/account/sessions'));
    expect(
      (here.id, here.device, here.madeFrom, here.usedFrom, here.by, here.current),
      ('s/1', 'Chrome on Windows', '192.0.2.1', null, 'certificate', true),
    );
    expect(here.made, DateTime.utc(2023, 11, 14, 22, 13, 20));
    expect(here.used.difference(here.made), const Duration(minutes: 10));
    expect(here.ends, isNotNull);
    expect((other.current, other.ends), (false, null));

    await api.endSignIn('s/1');
    expect((seen.last.method, seen.last.url.path), ('DELETE', '/base/api/v1/account/sessions/s%2F1'));
    await api.signOutOthers();
    expect((seen.last.method, seen.last.url.path), ('POST', '/base/api/v1/sign-out'));
    expect(seen.last.url.queryParameters, {'others': 'true'});
  });

  test('a key is no sign-in: the account route says so and gives no seconds', () {
    final key = AccountInfo.of({
      'name': 'admin',
      'rights': ['manage'],
      'by': 'key',
      'seconds': null,
    });
    expect((key.signedIn, key.seconds), (false, null));
  });

  test(
    'a sign-in for the browser\'s cookie asks for it, and posts the same body; the first question never does',
    () async {
      late http.Request seen;
      final api = HttpAreytoApi(
        base: Uri.parse('http://node.test/prefix'),
        token: null,
        client: MockClient((request) async {
          seen = request;
          return wire({'kind': 'done'});
        }),
      );
      await api.signIn(_password, givenUp: _waitForReply, cookie: true);
      expect(seen.url.path, '/prefix/api/v1/sign-in');
      expect(seen.url.queryParameters, {'cookie': 'true'});
      expect(wireToDart(seen.bodyBytes), {'name': 'ana', 'password': 'secret'});

      await api.signIn(const SignInRequest(SignInCall.certificate, {}), givenUp: _waitForReply, cookie: true);
      expect((seen.method, seen.url.path), ('POST', '/prefix/api/v1/sign-in/certificate'));
      expect(seen.url.queryParameters, {'cookie': 'true'});
      expect(seen.bodyBytes, isEmpty, reason: 'a certificate is in the connection');

      await api.signIn(const SignInRequest(SignInCall.offer, {}), givenUp: _waitForReply, cookie: true);
      expect((seen.method, '${seen.url}'), ('GET', 'http://node.test/prefix/api/v1/sign-in'));

      expect(() => api.signIn(const SignInRequest(SignInCall.code, {}), givenUp: _waitForReply), throwsArgumentError);
    },
  );
}
