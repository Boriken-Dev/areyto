import 'document_base_none.dart' if (dart.library.js_interop) 'document_base_web.dart' as here;

/// The node a web build was served by: the document's base URI (the origin and the prefix the server mounts the app
/// under), with no trailing slash, query or fragment. `null` off the web, and when the document has no usable base.
Uri? documentNode() => nodeAt(here.documentBase());

/// The node address in [base], a document's base URI: its scheme, host and path without a trailing slash.
Uri? nodeAt(String? base) {
  final uri = base == null ? null : Uri.tryParse(base);
  if (uri == null || !uri.hasAuthority || uri.host.isEmpty || !uri.scheme.startsWith('http')) return null;
  final path = uri.path.replaceAll(RegExp(r'/+$'), '');
  return Uri(scheme: uri.scheme, host: uri.host, port: uri.hasPort ? uri.port : null, path: path.isEmpty ? '' : path);
}

/// Loads the page again; nothing off the web.
void reloadPage() => here.reloadPage();
