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

  /// What the extension that starts turned off is set to.
  Map<String, Object?> mapper = {};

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
      case ('GET', ['forms', 'library']):
        return {'schema': libraryForm};
      default:
        throw ApiRefusal(404, 'no such route: $method $path', code: 'not_found');
    }
  }
}
