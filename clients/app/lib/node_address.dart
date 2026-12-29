import 'package:caney/web.dart' show servedBase;
import 'package:flutter/foundation.dart' show kIsWeb;

export 'reload_page_none.dart' if (dart.library.js_interop) 'reload_page_web.dart';

/// The node a web build was served by: the folder caney's [servedBase] names (the origin and the prefix the server
/// mounts the app under), with no trailing slash. `null` off the web, and when the page has no usable base.
Uri? documentNode() => nodeAt(servedBase());

/// Whether a node served the app: its cookie and origin are that node's, so no other node's address can work.
bool appServedByNode() => kIsWeb && documentNode() != null;

/// The node address in [base], a page's base address: its scheme, host and path without a trailing slash.
Uri? nodeAt(Uri? base) {
  if (base == null || !base.hasAuthority || base.host.isEmpty || !base.scheme.startsWith('http')) return null;
  final path = base.path.replaceAll(RegExp(r'/+$'), '');
  return Uri(
    scheme: base.scheme,
    host: base.host,
    port: base.hasPort ? base.port : null,
    path: path.isEmpty ? '' : path,
  );
}
