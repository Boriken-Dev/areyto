import 'dart:typed_data';

import 'package:http/http.dart' as http;

import 'api.dart';
import 'models.dart';
import 'wire.dart';

/// The media type of Guatiao's wire encoding, which the node answers in when asked.
const String wireMediaType = 'application/vnd.guatiao.wire';

/// [AreytoApi] over the node's HTTP API, every answer in Guatiao's wire encoding.
class HttpAreytoApi implements AreytoApi {
  HttpAreytoApi({required this.base, required this._key, http.Client? client}) : _client = client ?? http.Client();

  /// The node's address, with no trailing slash.
  final Uri base;
  final String _key;
  final http.Client _client;

  @override
  Map<String, String> get headers => {'Authorization': 'Bearer $_key'};

  Uri _uri(String path, [Map<String, String>? query]) =>
      base.replace(path: '${base.path}$path', queryParameters: query == null || query.isEmpty ? null : query);

  Future<Object?> _send(String method, String path, {Map<String, String>? query, Object? body}) async {
    final request = http.Request(method, _uri(path, query))
      ..headers.addAll(headers)
      ..headers['Accept'] = wireMediaType;
    if (body != null) {
      request.headers['Content-Type'] = wireMediaType;
      request.bodyBytes = dartToWire(body);
    }
    final http.StreamedResponse streamed;
    try {
      streamed = await _client.send(request);
    } on Exception catch (e) {
      throw ApiRefusal(0, '$e');
    }
    final response = await http.Response.fromStream(streamed);
    final answer = _read(response);
    if (response.statusCode >= 200 && response.statusCode < 300) return answer;
    final f = Fields.of(answer);
    throw ApiRefusal(
      response.statusCode,
      f.text('error', response.reasonPhrase ?? '${response.statusCode}'),
      code: f.maybeText('code'),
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

  Map<String, String> _q(String query, [Map<String, String> more = const {}]) => {
    if (query.isNotEmpty) 'q': query,
    ...more,
  };

  @override
  Future<ItemsPage> items({String query = '', int offset = 0, int limit = 100}) async =>
      ItemsPage.of(await _send('GET', '/api/v1/items', query: _q(query, {'offset': '$offset', 'limit': '$limit'})));

  @override
  Future<ItemDetail> item(String ref) async => ItemDetail.of(await _send('GET', '/api/v1/items/$ref'));

  @override
  Future<Catalog> catalog() async => Catalog.of(await _send('GET', '/api/v1/types'));

  @override
  Future<MapAnswer> map({String query = '', required int zoom, String? box}) async =>
      MapAnswer.of(await _send('GET', '/api/v1/map', query: _q(query, {'zoom': '$zoom', 'box': ?box})));

  @override
  Future<List<TileSet>> tileSets() async => Fields.of(await _send('GET', '/api/v1/tiles')).list('sets', TileSet.of);

  @override
  String tileTemplate(String set) => '${_uri('/api/v1/tiles/${Uri.encodeComponent(set)}')}/{z}/{x}/{y}';

  @override
  Future<Timeline> timeline({String query = '', String unit = 'year'}) async =>
      Timeline.of(await _send('GET', '/api/v1/timeline', query: _q(query, {'unit': unit})));

  @override
  Future<Graph> graph({String query = ''}) async => Graph.of(await _send('GET', '/api/v1/graph', query: _q(query)));

  @override
  Future<List<Offer>> targets(String ref) async =>
      Fields.of(await _send('GET', '/api/v1/items/$ref/targets')).list('targets', Offer.of);

  @override
  Future<List<Item>> parts(String ref) async =>
      Fields.of(await _send('GET', '/api/v1/items/$ref/parts')).list('parts', Item.of);

  @override
  Future<String> play(String ref, {required String target, String destination = ''}) async => Fields.of(
    await _send(
      'POST',
      '/api/v1/items/$ref/play',
      body: {'target': target, 'destination': destination, 'options': <String, Object?>{}},
    ),
  ).text('session');

  @override
  Future<Ticket> ticket(String ref) async => Ticket.of(await _send('POST', '/api/v1/items/$ref/ticket'));

  @override
  Future<List<LibraryInfo>> libraries() async =>
      Fields.of(await _send('GET', '/api/v1/libraries')).list('libraries', LibraryInfo.of);
}
