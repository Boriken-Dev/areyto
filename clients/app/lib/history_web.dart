import 'package:web/web.dart' as web;

/// Goes one entry back in the browser's history.
const void Function() historyBack = _back;

void _back() => web.window.history.back();
