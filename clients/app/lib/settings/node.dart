// The node's routes the settings ask, and what they answer. A record is kept as the plain map it came as, so that
// saving one writes back what no page shows.

import '../api/api.dart';
import '../api/models.dart' show Fields;

typedef Record = Map<String, Object?>;

/// What the last scan of a library to end reported.
class LastScan {
  const LastScan({
    required this.at,
    this.error,
    this.added = 0,
    this.changed = 0,
    this.unchanged = 0,
    this.gone = 0,
    this.unrecognised = 0,
    this.noticeCount = 0,
    this.notices = const [],
    this.jobsFailed = 0,
  });

  factory LastScan.of(Fields f) => LastScan(
    at: DateTime.fromMillisecondsSinceEpoch(f.integer('at') * 1000),
    error: f.maybeText('error'),
    added: f.integer('new'),
    changed: f.integer('changed'),
    unchanged: f.integer('unchanged'),
    gone: f.integer('gone'),
    unrecognised: f.integer('unrecognised'),
    noticeCount: f.integer('notice_count'),
    notices: f.list('notices', (n) => Fields.of(n).text('text')),
    jobsFailed: f.maybe('jobs')?.integer('failed') ?? 0,
  );

  final DateTime at;

  /// Why it ended without finishing; the counts are nothing then.
  final String? error;
  final int added, changed, unchanged, gone, unrecognised, noticeCount, jobsFailed;
  final List<String> notices;
}

/// Whether a library is being scanned, and what its last scan reported.
class Scans {
  const Scans({this.scanning = false, this.last});

  final bool scanning;
  final LastScan? last;
}

/// A source as the node keeps it: the provider that reads it and that provider's settings.
class Source {
  const Source({required this.provider, this.settings = const <String, Object?>{}, this.values = const []});

  final String provider;
  final Object? settings;
  final List<Object?> values;
}

/// A provider the node loaded.
class Plugin {
  const Plugin({required this.id, required this.name, this.kinds = const [], this.unavailable, this.off});

  factory Plugin.of(Object? value) {
    final f = Fields.of(value);
    return Plugin(
      id: f.text('id'),
      name: f.maybeText('name') ?? f.text('id'),
      kinds: f.texts('kinds'),
      unavailable: f.maybeText('unavailable'),
      off: f.maybeText('off'),
    );
  }

  final String id, name;
  final List<String> kinds;

  /// Why it cannot run on this server.
  final String? unavailable;

  /// Why it is not in use although it can run.
  final String? off;
}

/// A settings form as the node answers it: the schema and the form drawn over it, none where nothing is set.
class FormAnswer {
  const FormAnswer({this.schema, this.form, this.settings});

  factory FormAnswer.of(Object? value) {
    final f = Fields.of(value);
    return FormAnswer(schema: f.maybe('schema')?.map, form: f.maybe('form')?.map, settings: f.map['settings']);
  }

  final Map<String, Object?>? schema, form;

  /// The values it holds now, where the node answers them beside the form.
  final Object? settings;
}

class SettingsNode {
  const SettingsNode(this.api);

  final AreytoApi api;

  static String _segment(String id) => Uri.encodeComponent(id);

  Future<Fields> _get(String path) async => Fields.of(await api.send('GET', path));

  Future<List<Record>> libraries() async =>
      (await _get('/api/v1/libraries')).list('libraries', (l) => Fields.of(l).map);

  Future<void> putLibrary(String id, Record record) =>
      api.send('PUT', '/api/v1/libraries/${_segment(id)}', body: record);

  Future<void> removeLibrary(String id) => api.send('DELETE', '/api/v1/libraries/${_segment(id)}');

  /// How many items the library of [id] shows.
  Future<int> itemCount(String id) async => (await api.items(query: 'library:$id', limit: 1)).total;

  Future<Scans> scans(String id) async {
    final f = await _get('/api/v1/libraries/${_segment(id)}/scans');
    final last = f.maybe('last');
    return Scans(scanning: f.flag('scanning'), last: last == null ? null : LastScan.of(last));
  }

  /// Starts a scan; a [full] one reads every file again.
  Future<void> scan(String id, {bool full = false}) =>
      api.send('POST', '/api/v1/libraries/${_segment(id)}/scans', body: full ? const {'full': true} : null);

  Future<Map<String, Source>> sources() async {
    final sources = (await _get('/api/v1/sources')).maybe('sources')?.map ?? const {};
    return {
      for (final MapEntry(:key, :value) in sources.entries)
        key: switch (Fields.of(value)) {
          final f => Source(
            provider: f.text('provider'),
            settings: f.map['settings'],
            values: f.list('values', (v) => v),
          ),
        },
    };
  }

  Future<void> putSource(String id, Source source) => api.send(
    'PUT',
    '/api/v1/sources/${_segment(id)}',
    body: {'provider': source.provider, 'settings': source.settings, 'values': source.values},
  );

  Future<void> removeSource(String id) => api.send('DELETE', '/api/v1/sources/${_segment(id)}');

  Future<List<Plugin>> plugins() async => (await _get('/api/v1/plugins')).list('providers', Plugin.of);

  Future<void> putProvider(String id, Object? settings) =>
      api.send('PUT', '/api/v1/providers/${_segment(id)}/settings', body: settings);

  Future<FormAnswer> familyForm(String family) async => FormAnswer.of(await api.send('GET', '/api/v1/forms/$family'));

  Future<FormAnswer> providerForm(String id) async =>
      FormAnswer.of(await api.send('GET', '/api/v1/providers/${_segment(id)}/form'));
}
