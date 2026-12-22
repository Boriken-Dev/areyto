import 'package:web/web.dart' as web;

import 'layout_store.dart';

/// The browser's local storage, each key under `areyto.layout.`; a browser that refuses it (private windows may) keeps
/// the choices for the page's life only.
LayoutStore lasting() => _LocalLayoutStore();

class _LocalLayoutStore extends MemoryLayoutStore {
  static const String _prefix = 'areyto.layout.';

  @override
  String? read(String key) {
    try {
      return web.window.localStorage.getItem('$_prefix$key') ?? super.read(key);
    } on Object {
      return super.read(key);
    }
  }

  @override
  void write(String key, String value) {
    try {
      web.window.localStorage.setItem('$_prefix$key', value);
    } on Object {
      // Kept in memory below.
    }
    super.write(key, value);
  }
}
