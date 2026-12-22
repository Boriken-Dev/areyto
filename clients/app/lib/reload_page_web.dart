import 'package:web/web.dart' as web;

/// Loads the page again, for the parts of a build the node no longer serves.
void reloadPage() => web.window.location.reload();
