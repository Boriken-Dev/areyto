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

/// How many of a library's items have lost their file, and what the first of them are called.
class MissingFiles {
  const MissingFiles({this.count = 0, this.names = const []});

  final int count;
  final List<String> names;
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

/// An account: one the node keeps (`password`, `key`), or one of its directory's (`directory`).
class NodeAccount {
  const NodeAccount({
    required this.name,
    required this.kind,
    this.groups = const [],
    this.disabled = false,
    this.unreadable,
  });

  factory NodeAccount.of(Object? value) {
    final f = Fields.of(value);
    return NodeAccount(
      name: f.text('name'),
      kind: f.text('kind'),
      groups: f.texts('groups'),
      disabled: f.flag('disabled'),
      unreadable: f.maybeText('unreadable_reason'),
    );
  }

  final String name, kind;
  final List<String> groups;
  final bool disabled;

  /// Why it cannot be used.
  final String? unreadable;
}

/// The rights of a group, a person or everyone.
class NodeGrant {
  const NodeGrant(this.subject, this.rights);

  factory NodeGrant.of(Object? value) {
    final f = Fields.of(value);
    return NodeGrant(f.text('subject'), f.texts('rights'));
  }

  final String subject;
  final List<String> rights;
}

/// The grants, the rights there are in the node's words, and whether its configuration file sets them.
class NodeGrants {
  const NodeGrants({this.configured = false, this.grants = const [], this.rights = const []});

  factory NodeGrants.of(Object? value) {
    final f = Fields.of(value);
    return NodeGrants(
      configured: f.flag('configured'),
      grants: f.list('grants', NodeGrant.of),
      rights: f.list('rights', (r) {
        final right = Fields.of(r);
        return (name: right.text('name'), about: right.text('about'));
      }),
    );
  }

  final bool configured;
  final List<NodeGrant> grants;
  final List<({String name, String about})> rights;
}

/// The server as it says it is.
class NodeServer {
  const NodeServer({
    required this.version,
    required this.uptime,
    this.nodes = const [],
    this.catalog,
    this.jobs = const {},
    this.failed = const [],
    this.disks = const [],
    this.configFile,
    this.configSays,
  });

  factory NodeServer.of(Object? value) {
    final f = Fields.of(value);
    final catalog = f.maybe('catalog');
    final jobs = f.maybe('jobs');
    return NodeServer(
      version: f.text('version'),
      uptime: Duration(seconds: f.integer('uptime_s')),
      nodes: f.list('nodes', (n) {
        final node = Fields.of(n);
        final seen = node.integer('seen');
        return (
          id: node.text('id'),
          leader: node.flag('leader'),
          own: node.flag('this'),
          seen: seen == 0 ? null : DateTime.fromMillisecondsSinceEpoch(seen * 1000),
        );
      }),
      catalog: catalog == null
          ? null
          : (
              kind: catalog.text('kind'),
              location: catalog.text('location'),
              version: catalog.integer('version'),
              size: catalog.map['size'] == null ? null : catalog.integer('size'),
            ),
      jobs: {for (final key in jobs?.map.keys ?? const <String>[]) key: jobs!.integer(key)},
      failed: f.list('failed', (j) {
        final job = Fields.of(j);
        return (
          id: job.integer('id'),
          item: job.text('item'),
          title: job.maybeText('title'),
          task: job.text('task'),
          reason: job.maybeText('reason'),
        );
      }),
      disks: f.list('disks', (d) {
        final disk = Fields.of(d);
        return (
          path: disk.text('path'),
          free: disk.map['free'] == null ? null : disk.integer('free'),
          total: disk.map['total'] == null ? null : disk.integer('total'),
        );
      }),
      configFile: f.maybe('config')?.maybeText('file'),
      configSays: f.maybe('config')?.map['says'],
    );
  }

  final String version;
  final Duration uptime;
  final List<({String id, bool leader, bool own, DateTime? seen})> nodes;
  final ({String kind, String location, int version, int? size})? catalog;

  /// How many jobs are in each state.
  final Map<String, int> jobs;
  final List<({int id, String item, String? title, String task, String? reason})> failed;
  final List<({String path, int? free, int? total})> disks;
  final String? configFile;
  final Object? configSays;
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

  Future<MissingFiles> missing(String id) async {
    final f = await _get('/api/v1/libraries/${_segment(id)}/missing');
    return MissingFiles(
      count: f.integer('count'),
      names: f.list('items', (i) {
        final item = Fields.of(i);
        return item.maybeText('title') ?? item.text('key');
      }),
    );
  }

  /// Takes the items whose file is gone out of the catalog.
  Future<void> clearMissing(String id) => api.send('DELETE', '/api/v1/libraries/${_segment(id)}/missing');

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

  Future<List<NodeAccount>> accounts() async => (await _get('/api/v1/accounts')).list('accounts', NodeAccount.of);

  /// Makes an account, and answers its key when it signs in with one.
  Future<String?> addAccount(
    String name, {
    required String kind,
    String? password,
    List<String> groups = const [],
  }) async {
    final made = await api.send(
      'POST',
      '/api/v1/accounts',
      body: {'name': name, 'kind': kind, 'password': ?password, 'groups': groups},
    );
    return Fields.of(made).maybeText('key');
  }

  Future<void> changeAccount(String name, {List<String>? groups, bool? disabled, String? password}) => api.send(
    'PATCH',
    '/api/v1/accounts/${_segment(name)}',
    body: {'groups': ?groups, 'disabled': ?disabled, 'password': ?password},
  );

  Future<void> removeAccount(String name) => api.send('DELETE', '/api/v1/accounts/${_segment(name)}');

  /// A new key in place of the account's, answered once.
  Future<String?> rotateKey(String name) async =>
      Fields.of(await api.send('POST', '/api/v1/keys/${_segment(name)}/rotate')).maybeText('key');

  Future<void> endSignIns(String name) => api.send('DELETE', '/api/v1/accounts/${_segment(name)}/sign-ins');

  Future<NodeGrants> grants() async => NodeGrants.of(await api.send('GET', '/api/v1/grants'));

  Future<void> putGrant(String subject, List<String> rights) =>
      api.send('PUT', '/api/v1/grants/${_segment(subject)}', body: {'rights': rights});

  Future<void> removeGrant(String subject) => api.send('DELETE', '/api/v1/grants/${_segment(subject)}');

  Future<NodeServer> server() async => NodeServer.of(await api.send('GET', '/api/v1/server'));

  /// Queues the failed job [id] again, or every failed one.
  Future<void> retryJobs([int? id]) => api.send('POST', '/api/v1/jobs/retry', body: {'id': ?id});

  Future<FormAnswer> familyForm(String family) async => FormAnswer.of(await api.send('GET', '/api/v1/forms/$family'));

  Future<FormAnswer> providerForm(String id) async =>
      FormAnswer.of(await api.send('GET', '/api/v1/providers/${_segment(id)}/form'));
}
