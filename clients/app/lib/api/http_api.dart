import 'dart:typed_data';

import 'package:caney_access/caney_access.dart' show SignInCall, SignInRequest;
import 'package:http/http.dart' as http;

import 'api.dart';
import 'models.dart';
import 'wire.dart';

/// The media type of Guatiao's wire encoding, which the node answers in when asked.
const String wireMediaType = 'application/vnd.guatiao.wire';

/// [path] under [base]'s own path (the prefix the node is mounted under), whatever slashes [base] ends in.
Uri _at(Uri base, String path, [Map<String, String>? query]) =>
    base.replace(path: '${_prefix(base)}$path', queryParameters: query == null || query.isEmpty ? null : query);

String _prefix(Uri base) => base.path.replaceAll(RegExp(r'/+$'), '');

/// [answer] with each of the node's own addresses made one under [base], where this client reaches the node: a bare path
/// (`url` or `path` under `/api/`) is put under [base]'s prefix, which the node does not know, and a `url` that comes
/// with its `path` is that path at [base]. The node writes such a `url` with its public address, and a browser that has
/// the page from another one refuses to read pictures and playlists from there.
Object? _mounted(Uri base, Object? answer) {
  final prefix = _prefix(base);
  String? own(Object? v) => v is String && v.startsWith('/api/') ? '$prefix$v' : null;
  Object? walk(Object? v) => switch (v) {
    final Map m => {
      for (final e in m.entries)
        e.key: switch (e.key) {
          'url' when e.value is String =>
            own(e.value) ?? (own(m['path']) == null ? e.value : '${base.origin}${own(m['path'])}'),
          'path' => own(e.value) ?? walk(e.value),
          _ => walk(e.value),
        },
    },
    // Bytes are a list too, and hold no address.
    final TypedData bytes => bytes,
    final List l => [for (final x in l) walk(x)],
    _ => v,
  };
  return walk(answer);
}

/// Sends [request] asking for the wire encoding, and answers the model it carries; a status outside 2xx throws the
/// node's refusal, and a node that cannot be reached throws status 0.
Future<Object?> _exchange(http.Client client, http.Request request, {Object? body}) async {
  final response = await _answered(client, request, body: body);
  final answer = _read(response);
  if (response.statusCode >= 200 && response.statusCode < 300) return answer;
  throw _refusal(response, answer);
}

/// Sends [request] asking for the wire encoding, and answers whatever comes back; a node that cannot be reached throws
/// status 0.
Future<http.Response> _answered(http.Client client, http.Request request, {Object? body}) async {
  request.headers['Accept'] = wireMediaType;
  if (body != null) {
    request.headers['Content-Type'] = wireMediaType;
    request.bodyBytes = dartToWire(body);
  }
  try {
    // An aborted request throws here, at the send or while its body comes.
    return await http.Response.fromStream(await client.send(request));
  } on Exception catch (e) {
    throw ApiRefusal(0, '$e');
  }
}

/// Why the node refused, by its [answer] in a response outside 2xx.
ApiRefusal _refusal(http.Response response, Object? answer) {
  final f = Fields.of(answer);
  final wait = int.tryParse(response.headers['retry-after'] ?? '');
  return ApiRefusal(
    response.statusCode,
    f.text('error', response.reasonPhrase ?? '${response.statusCode}'),
    code: f.maybeText('code'),
    retryAfter: wait == null ? null : Duration(seconds: wait),
    why: f.texts('why'),
  );
}

/// The answer's model, when it is in the wire encoding; a refusal from a byte route may come in another.
Object? _read(http.Response response) {
  final type = response.headers['content-type'] ?? '';
  if (response.bodyBytes.isEmpty || !type.toLowerCase().startsWith(wireMediaType)) return null;
  try {
    return wireToDart(Uint8List.fromList(response.bodyBytes));
  } on Exception {
    return null;
  }
}

/// [AreytoApi] over the node's HTTP API, every answer in Guatiao's wire encoding.
class HttpAreytoApi implements AreytoApi {
  /// The token is a key, or a sign-in's token; none where the browser's cookie signs the page in. [onUnauthorized] is
  /// told when the node stops accepting either.
  HttpAreytoApi({required this.base, required this._token, http.Client? client, this.onUnauthorized})
    : _client = client ?? http.Client();

  /// The node's address, with no trailing slash.
  final Uri base;
  String? _token;
  final http.Client _client;

  /// Called when the node answers 401: the key was removed, or the sign-in lapsed or was ended.
  final void Function()? onUnauthorized;

  @override
  Map<String, String> get headers => switch (_token) {
    final token? => {'Authorization': 'Bearer $token'},
    null => const {},
  };

  Uri _uri(String path, [Map<String, String>? query]) => _at(base, path, query);

  @override
  Future<(int, Object?)> signIn(SignInRequest request, {required Future<void> givenUp, bool cookie = false}) async {
    final (method, path) = switch (request.call) {
      SignInCall.offer => ('GET', '/api/v1/sign-in'),
      SignInCall.password => ('POST', '/api/v1/sign-in'),
      SignInCall.certificate => ('POST', '/api/v1/sign-in/certificate'),
      final other => throw ArgumentError.value(other, 'request', 'a node has no route for it'),
    };
    final uri = _uri(path, cookie && method == 'POST' ? {'cookie': 'true'} : null);
    final asked = http.AbortableRequest(method, uri, abortTrigger: givenUp);
    final body = request.body.isEmpty ? null : request.body;
    final response = await _answered(_client, asked, body: body);
    return (response.statusCode, _read(response));
  }

  @override
  Future<Object?> send(
    String method,
    String path, {
    Map<String, String>? query,
    Object? body,
    Future<void>? cancel,
  }) async {
    final request =
        (cancel == null
              ? http.Request(method, _uri(path, query))
              : http.AbortableRequest(method, _uri(path, query), abortTrigger: cancel))
          ..headers.addAll(headers);
    try {
      return _mounted(base, await _exchange(_client, request, body: body));
    } on ApiRefusal catch (e) {
      if (e.unauthorized) onUnauthorized?.call();
      rethrow;
    }
  }

  Map<String, String> _q(String query, [Map<String, String> more = const {}]) => {
    if (query.isNotEmpty) 'q': query,
    ...more,
  };

  @override
  Future<ItemsPage> items({
    String query = '',
    int offset = 0,
    int limit = 100,
    String sort = '',
    bool counts = false,
    Future<void>? cancel,
  }) async => ItemsPage.of(
    await send(
      'GET',
      '/api/v1/items',
      query: _q(query, {
        'offset': '$offset',
        'limit': '$limit',
        if (sort.isNotEmpty) 'sort': sort,
        if (counts) 'counts': 'true',
      }),
      cancel: cancel,
    ),
  );

  @override
  Future<ItemDetail> item(String ref) async => ItemDetail.of(await send('GET', '/api/v1/items/$ref'));

  @override
  Future<Catalog> catalog() async => Catalog.of(await send('GET', '/api/v1/types'));

  @override
  Future<MapAnswer> map({String query = '', required int zoom, String? box}) async =>
      MapAnswer.of(await send('GET', '/api/v1/map', query: _q(query, {'zoom': '$zoom', 'box': ?box})));

  @override
  Future<List<TileSet>> tileSets() async => Fields.of(await send('GET', '/api/v1/tiles')).list('sets', TileSet.of);

  @override
  String tileTemplate(String set) => '${_uri('/api/v1/tiles/${Uri.encodeComponent(set)}')}/{z}/{x}/{y}';

  @override
  Future<Timeline> timeline({String query = '', String unit = 'year'}) async =>
      Timeline.of(await send('GET', '/api/v1/timeline', query: _q(query, {'unit': unit})));

  @override
  Future<Graph> graph({String query = ''}) async => Graph.of(await send('GET', '/api/v1/graph', query: _q(query)));

  @override
  Future<List<Offer>> targets(String ref) async =>
      Fields.of(await send('GET', '/api/v1/items/$ref/targets')).list('targets', Offer.of);

  @override
  Future<List<OutputOffer>> outputs(String ref, {Future<void>? cancel}) async =>
      Fields.of(await send('GET', '/api/v1/items/$ref/outputs', cancel: cancel)).list('offers', OutputOffer.of);

  @override
  Future<Uint8List> read(String path, {required String accept, Future<void>? cancel}) async {
    // The path is under the prefix already, as every address of an answer is.
    final uri = base.resolve(path);
    final request =
        (cancel == null ? http.Request('GET', uri) : http.AbortableRequest('GET', uri, abortTrigger: cancel))
          ..headers.addAll(headers)
          ..headers['Accept'] = '$accept, $wireMediaType';
    final http.Response response;
    try {
      response = await http.Response.fromStream(await _client.send(request));
    } on Exception catch (e) {
      throw ApiRefusal(0, '$e');
    }
    if (response.statusCode >= 200 && response.statusCode < 300) return response.bodyBytes;
    if (response.statusCode == 401) onUnauthorized?.call();
    throw _refusal(response, _read(response));
  }

  @override
  Future<List<Item>> parts(String ref, {String query = ''}) async =>
      Fields.of(await send('GET', '/api/v1/items/$ref/parts', query: _q(query))).list('parts', Item.of);

  @override
  Future<Item> setVisibility(String ref, String visibility) async =>
      ItemDetail.of(await send('PUT', '/api/v1/items/$ref/visibility', body: {'visibility': visibility})).item;

  @override
  Future<Item> makePart(String ref, {required String title, required int first, required int last}) async {
    final made = await send('POST', '/api/v1/items/$ref/parts', body: {'title': title, 'first': first, 'last': last});
    // The item itself, or wrapped as the item route answers it.
    final f = Fields.of(made);
    return Item.of(f.maybe('item') == null ? made : f.map['item']);
  }

  @override
  String artworkUrl(String ref, String role, {int edge = 512}) =>
      '${_uri('/api/v1/items/$ref/artwork/${Uri.encodeComponent(role)}', {'edge': '$edge'})}';

  @override
  String chapterArtUrl(String ref, int place, {int edge = 512}) =>
      '${_uri('/api/v1/items/$ref/artwork/thumb', {'chapter': '$place', 'edge': '$edge'})}';

  @override
  String contentUrl(String ref, {int? maxEdge}) =>
      '${_uri('/api/v1/items/$ref/content', maxEdge == null ? null : {'limit.max_edge': '$maxEdge'})}';

  @override
  Future<ItemMatches> matches(String ref) async => ItemMatches.of(await send('GET', '/api/v1/items/$ref/matches'));

  @override
  Future<void> chooseMatch(
    String ref, {
    required String provider,
    String? key,
    bool none = false,
    bool again = false,
  }) async => send(
    'POST',
    '/api/v1/items/$ref/matches',
    body: {'provider': provider, 'key': ?key, if (none) 'none': true, if (again) 'again': true},
  );

  @override
  String candidatePictureUrl(String ref, String provider, int index, {int edge = 256}) =>
      '${_uri('/api/v1/items/$ref/matches/${Uri.encodeComponent(provider)}/candidates/$index/picture', {'edge': '$edge'})}';

  @override
  Future<String> play(
    String ref, {
    required String target,
    String destination = '',
    Duration? start,
    bool paused = false,
  }) async => Fields.of(
    await send(
      'POST',
      '/api/v1/items/$ref/play',
      body: {
        'target': target,
        'destination': destination,
        'options': <String, Object?>{},
        if (start != null) 'start': {'ms': start.inMilliseconds},
        if (paused) 'paused': true,
      },
    ),
  ).text('session');

  @override
  Future<List<TargetSession>> sessions() async =>
      Fields.of(await send('GET', '/api/v1/sessions')).list('sessions', TargetSession.of);

  @override
  Future<void> command(String session, String name, [Object? value]) async =>
      send('POST', '/api/v1/sessions/${Uri.encodeComponent(session)}/commands', body: {'name': name, 'value': ?value});

  @override
  Future<Ticket> ticket(String ref) async => Ticket.of(await send('POST', '/api/v1/items/$ref/ticket'));

  @override
  Future<Playback> playback(String ref, PlaybackAsk ask) async =>
      Playback.of(await send('POST', '/api/v1/items/$ref/playback', body: ask.body));

  @override
  Future<List<LibraryInfo>> libraries({Future<void>? cancel}) async =>
      Fields.of(await send('GET', '/api/v1/libraries', cancel: cancel)).list('libraries', LibraryInfo.of);

  @override
  Future<UserState> state(String ref) async => UserState.of(await send('GET', '/api/v1/items/$ref/state'));

  @override
  Future<UserState> putPlace(String ref, {int? positionMs, int? unit, bool finished = false}) async => UserState.of(
    await send(
      'PUT',
      '/api/v1/items/$ref/state/place',
      body: {'position_ms': ?positionMs, 'unit': ?unit, 'finished': finished},
    ),
  );

  @override
  Future<UserState> setHidden(String ref, bool hidden) async =>
      UserState.of(await send('PUT', '/api/v1/items/$ref/state/hidden', body: {'hidden': hidden}));

  @override
  Future<List<Map<String, Object?>>> rows(String session, {int offset = 0, int count = 100}) async => Fields.of(
    await send(
      'GET',
      '/api/v1/sessions/${Uri.encodeComponent(session)}/rows',
      query: {'offset': '$offset', 'count': '$count'},
    ),
  ).list('rows', (r) => Fields.of(r).map);

  @override
  Future<PagePixels> page(String session, int unit, {required int width, required int height}) async => PagePixels.of(
    await send(
      'GET',
      '/api/v1/sessions/${Uri.encodeComponent(session)}/pages/$unit',
      query: {'width': '$width', 'height': '$height'},
    ),
  );

  @override
  Future<void> stop(String session) async => send('DELETE', '/api/v1/sessions/${Uri.encodeComponent(session)}');

  @override
  Future<AccountInfo> account() async => AccountInfo.of(await send('GET', '/api/v1/account'));

  @override
  Future<String> newKey() async {
    final key = Fields.of(await send('POST', '/api/v1/account/key')).text('key');
    // A key starts `ck_`; a sign-in's token is not replaced by one.
    if (_token?.startsWith('ck_') ?? false) _token = key;
    return key;
  }

  @override
  Future<void> signOut({bool everywhere = false, Future<void>? cancel}) async => everywhere
      ? send('POST', '/api/v1/sign-out', query: {'everywhere': 'true'}, cancel: cancel)
      : send('DELETE', '/api/v1/sign-in', cancel: cancel);

  @override
  Future<List<AccountSignIn>> signIns() async =>
      Fields.of(await send('GET', '/api/v1/account/sessions')).list('sessions', AccountSignIn.of);

  @override
  Future<void> endSignIn(String id) async => send('DELETE', '/api/v1/account/sessions/${Uri.encodeComponent(id)}');

  @override
  Future<void> signOutOthers() async => send('POST', '/api/v1/sign-out', query: {'others': 'true'});
}
