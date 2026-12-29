import 'package:flutter/foundation.dart';

import 'layout_store_none.dart' if (dart.library.js_interop) 'layout_store_web.dart' as here;

/// Where the app keeps a person's layout choices (the view each section shows, whether a panel is open, how an item is
/// shown as it plays), by key. Only such choices: never a credential.
///
/// Stands in for caney's `LayoutStore` (the shell primitives), which replaces it when caney ships them.
abstract class LayoutStore extends ChangeNotifier {
  String? read(String key);

  void write(String key, String value);

  /// The store that outlives the page where the platform has one (the browser's local storage), else one in memory.
  static LayoutStore lasting() => here.lasting();
}

/// A [LayoutStore] in memory, for the life of the process.
class MemoryLayoutStore extends LayoutStore {
  MemoryLayoutStore([Map<String, String>? initial]) : _values = {...?initial};

  final Map<String, String> _values;

  @override
  String? read(String key) => _values[key];

  @override
  void write(String key, String value) {
    if (_values[key] == value) return;
    _values[key] = value;
    notifyListeners();
  }
}
