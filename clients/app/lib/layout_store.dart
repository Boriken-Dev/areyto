import 'package:flutter/foundation.dart';

/// Where the app keeps a person's layout choices (the view each section shows), by key.
///
/// Stands in for caney's `LayoutStore` (the shell primitives), which replaces it when caney ships them.
abstract class LayoutStore extends ChangeNotifier {
  String? read(String key);

  void write(String key, String value);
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
