// A node's settings routes kept in memory, behind a FakeApi: libraries, their folders and scans, and the forms.

import 'package:areyto_app/api/api.dart';
import 'package:areyto_app/api/models.dart';

import 'fake_api.dart';

/// What stands for a secret, as the node writes it.
const String redacted = '[redacted]';

/// The provider of the test's folders, its settings holding a secret.
const Map<String, Object?> folderForm = {
  'type': 'object',
  'properties': {
    'root': {'type': 'string', 'title': 'Folder'},
    'password': {'type': 'string', 'title': 'Password', 'x-sensitive': true},
  },
  'required': ['root'],
};

const Map<String, Object?> libraryForm = {
  'type': 'object',
  'properties': {
    'id': {'type': 'string'},
    'name': {'type': 'string', 'default': ''},
    'sources': {
      'type': 'array',
      'items': {'type': 'string'},
    },
    'settings': {
      'type': 'object',
      'properties': {
        'scan_every_s': {'type': 'integer', 'default': 86400},
      },
    },
  },
  'required': ['id', 'sources'],
};

const Map<String, Object?> mapperForm = {
  'type': 'object',
  'properties': {
    'enabled': {'type': 'boolean', 'title': 'Use it', 'default': false},
    'address': {'type': 'string', 'title': 'Address'},
  },
};

Map<String, Object?> _copy(Object? value) => {
  if (value case final Map<Object?, Object?> map)
    for (final MapEntry(:key, :value) in map.entries) '$key': value,
};

class SettingsNodeFake {
  SettingsNodeFake({List<String> rights = const ['list', 'view', 'manage']}) {
    api = FakeApi()
      ..accountAnswer = AccountInfo(name: 'ana', rights: rights, seconds: 3600)
      ..routes = _answer
      ..itemsOf = ((query) =>
          query.startsWith('library:') ? [for (var i = 0; i < 3; i++) fakeItem('f$i', 'even')] : null);
  }

  late final FakeApi api;

  final Map<String, Map<String, Object?>> libraries = {};
  final Map<String, Map<String, Object?>> sources = {};

  /// The looks at a library's scan still to find it running.
  final Map<String, int> _running = {};
  final Map<String, Map<String, Object?>> _last = {};

  /// The items of each library whose file is gone, by their file's key.
  final Map<String, List<String>> missing = {};

  /// What the extension that starts turned off is set to.
  Map<String, Object?> mapper = {};

  /// The accounts, each with its password where it has one.
  final Map<String, Map<String, Object?>> accounts = {
    'ana': {
      'name': 'ana',
      'kind': 'password',
      'password': 'first password',
      'groups': <Object?>['admin'],
    },
  };
  final Map<String, Object?> grants = {
    'group:admin': <Object?>['full'],
  };

  /// Whether the configuration file sets the grants.
  bool configured = false;

  /// Whether [name] would sign in with [password].
  bool signsIn(String name, String password) =>
      accounts[name] != null && accounts[name]!['password'] == password && accounts[name]!['disabled'] != true;

  /// The jobs that failed, by id.
  final Map<int, String> failed = {7: 'the file could not be read'};

  /// The bodies of the sources put, in order.
  final List<Map<String, Object?>> put = [];

  Future<Object?> _answer(String method, String path, Object? body) async {
    final parts = path.substring('/api/v1/'.length).split('/').map(Uri.decodeComponent).toList();
    switch ((method, parts)) {
      case ('GET', ['libraries']):
        return {
          'libraries': [for (final l in libraries.values) _copy(l)],
        };
      case ('PUT', ['libraries', final id]):
        libraries[id] = _copy(body);
        return null;
      case ('DELETE', ['libraries', final id]):
        libraries.remove(id);
        return null;
      case ('GET', ['libraries', final id, 'scans']):
        final left = _running[id] ?? 0;
        if (left > 0) _running[id] = left - 1;
        return {'scanning': left > 0, 'last': ?_last[id]};
      case ('POST', ['libraries', final id, 'scans']):
        _running[id] = 1;
        _last[id] = {'at': DateTime.now().millisecondsSinceEpoch ~/ 1000, 'new': 3, 'changed': 0};
        return {'task': 't1'};
      case ('GET', ['libraries', final id, 'missing']):
        final gone = missing[id] ?? const [];
        return {
          'count': gone.length,
          'items': [
            for (final key in gone) {'ref': key, 'title': null, 'source': id, 'key': key, 'gone': 1},
          ],
        };
      case ('DELETE', ['libraries', final id, 'missing']):
        missing.remove(id);
        return null;
      case ('GET', ['sources']):
        return {
          'sources': {
            for (final MapEntry(:key, :value) in sources.entries)
              key: {
                ..._copy(value),
                'settings': {
                  ..._copy(value['settings']),
                  if (_copy(value['settings']).containsKey('password')) 'password': redacted,
                },
              },
          },
        };
      case ('PUT', ['sources', final id]):
        final source = _copy(body);
        put.add(source);
        final settings = _copy(source['settings']);
        if (settings['root'] == '/nowhere') {
          throw const ApiRefusal(400, 'shelf: `root`: there is no such folder', code: 'bad_request');
        }
        if (settings['password'] == redacted) {
          settings['password'] = _copy(sources[id]?['settings'])['password'];
        }
        sources[id] = {...source, 'settings': settings};
        return null;
      case ('DELETE', ['sources', final id]):
        sources.remove(id);
        return null;
      case ('GET', ['plugins']):
        return {
          'providers': [
            {
              'id': 'shelf',
              'name': 'Shelves',
              'kinds': ['areyto_source'],
            },
            {
              'id': 'mapper',
              'name': 'Mapper',
              'kinds': ['areyto_tiles'],
              'off': ?(mapper['enabled'] == true ? null : 'set `enabled` to use it'),
            },
          ],
        };
      case ('GET', ['providers', 'shelf', 'form']):
        return {'schema': folderForm};
      case ('GET', ['providers', 'mapper', 'form']):
        return {'schema': mapperForm, 'settings': _copy(mapper)};
      case ('PUT', ['providers', 'mapper', 'settings']):
        final settings = _copy(body);
        if (settings['address'] == 'nowhere') {
          throw const ApiRefusal(400, 'mapper: `address`: this is no address', code: 'bad_request');
        }
        mapper = settings;
        return null;
      case ('GET', ['accounts']):
        return {
          'accounts': [for (final a in accounts.values) _copy(a)..remove('password')],
        };
      case ('POST', ['accounts']):
        final account = _copy(body);
        final name = '${account['name']}';
        if (accounts.containsKey(name)) {
          throw ApiRefusal(409, '`name`: the account name `$name` is taken', code: 'conflict');
        }
        accounts[name] = account;
        return {'key': account['kind'] == 'key' ? 'ck_made-once' : null};
      case ('PATCH', ['accounts', final name]):
        if (name == 'ana' && _copy(body)['disabled'] == true) {
          throw const ApiRefusal(409, 'this would take away your own last way to `manage`', code: 'conflict');
        }
        accounts[name] = {...?accounts[name], ..._copy(body)};
        return null;
      case ('DELETE', ['accounts', final name]):
        if (name == 'ana') {
          throw const ApiRefusal(409, 'this would take away your own last way to `manage`', code: 'conflict');
        }
        accounts.remove(name);
        return null;
      case ('DELETE', ['accounts', _, 'sign-ins']):
        return null;
      case ('GET', ['grants']):
        return {
          'configured': configured,
          'grants': [
            for (final MapEntry(:key, :value) in grants.entries) {'subject': key, 'rights': value},
          ],
          'rights': [
            {'name': 'view', 'about': "Open an item's page"},
            {'name': 'manage', 'about': 'Change people, rights and settings'},
          ],
        };
      case ('PUT', ['grants', final subject]):
        grants[subject] = _copy(body)['rights'];
        return null;
      case ('DELETE', ['grants', final subject]):
        grants.remove(subject);
        return null;
      case ('GET', ['server']):
        return {
          'version': '1.2.3',
          'uptime_s': 3 * 86400 + 7200,
          'nodes': [
            {'id': 'attic', 'leader': true, 'this': true, 'seen': null},
          ],
          'catalog': {'kind': 'sqlite', 'location': '/data/catalog.db', 'version': 15, 'size': 2 * 1024 * 1024},
          'jobs': {'queued': 3 - failed.length, 'failed': failed.length},
          'failed': [
            for (final MapEntry(:key, :value) in failed.entries)
              {'id': key, 'item': 'i$key', 'title': 'A holiday', 'task': 'hash', 'reason': value},
          ],
          'disks': [
            {'path': '/data', 'free': 1024 * 1024, 'total': 4 * 1024 * 1024},
          ],
          'config': {
            'file': '/etc/areyto/areyto.cfg',
            'says': {
              'server': {'listen': '0.0.0.0:8650'},
              'database': {'location': redacted},
            },
          },
        };
      case ('POST', ['jobs', 'retry']):
        final id = _copy(body)['id'];
        id == null ? failed.clear() : failed.remove(id);
        return {'queued': 1};
      case ('GET', ['forms', 'library']):
        return {'schema': libraryForm};
      default:
        throw ApiRefusal(404, 'no such route: $method $path', code: 'not_found');
    }
  }
}
