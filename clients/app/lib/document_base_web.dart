import 'package:web/web.dart' as web;

/// The `<base>` tag's address resolved by the browser; without one, the page's origin (the base URI then is the page's
/// own address, which a deep link changes).
String? documentBase() => web.document.querySelector('base[href]') == null ? web.window.location.origin : web.document.baseURI;
