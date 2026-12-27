import 'package:material_ui/material_ui.dart' show ThemeMode;
import 'package:web/web.dart' as web;

/// Keeps [mode] where `caney_mode.js` reads it at the next load, by the page's own path.
void keepModeForFirstPaint(ThemeMode mode) {
  try {
    // The browser's own reading of the address, as the script's: Dart's would undo an escape.
    final key = 'caney.mode:${web.URL(web.document.baseURI).pathname}';
    final storage = web.window.localStorage;
    if (mode == ThemeMode.system) {
      storage.removeItem(key);
    } else {
      storage.setItem(key, mode.name);
    }
  } on Object {
    // A page that may keep nothing follows the system.
  }
}
