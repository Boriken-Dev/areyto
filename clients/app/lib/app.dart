import 'dart:async';

import 'package:material_ui/material_ui.dart';

import 'api/api.dart';
import 'api/http_api.dart';
import 'api/models.dart';
import 'layout_store.dart';
import 'sections/item.dart';
import 'sections/library.dart';
import 'shell/scaffold_shell.dart';
import 'sign_in.dart';
import 'strings.dart';
import 'targets/registry.dart';

/// The app: sign in to a node, then its catalog by section.
class AreytoApp extends StatefulWidget {
  const AreytoApp({super.key, this.session, this.registry, this.makeApi, this.signIn});

  /// A node already signed in to; the sign-in screen first when unset.
  final NodeSession? session;
  final TargetRegistry? registry;

  /// How the sign-in screen makes a client and signs in; the node's HTTP API when unset.
  final ApiFactory? makeApi;
  final PasswordSignIn? signIn;

  @override
  State<AreytoApp> createState() => _AreytoAppState();
}

class _AreytoAppState extends State<AreytoApp> {
  NodeSession? _session;
  Uri? _base;
  String? _notice;
  Timer? _lapse;
  final LayoutStore _layout = MemoryLayoutStore();

  @override
  void initState() {
    super.initState();
    final session = widget.session;
    if (session != null) _start(session);
  }

  @override
  void dispose() {
    _lapse?.cancel();
    _layout.dispose();
    super.dispose();
  }

  /// Holds [session], and asks for sign-in again when its token lapses. The token is kept in memory only.
  void _start(NodeSession session) {
    _lapse?.cancel();
    _session = session;
    _base = session.base;
    _notice = null;
    final lasts = session.lasts;
    _lapse = lasts == null ? null : Timer(lasts, _ended);
  }

  void _signedIn(NodeSession session) => setState(() => _start(session));

  /// The node no longer takes the token: it lapsed, was ended elsewhere, or its key was removed.
  void _ended() {
    if (!mounted || _session == null) return;
    _lapse?.cancel();
    setState(() {
      _session = null;
      _notice = strings.signInLapsed;
    });
  }

  void _signOut() {
    final session = _session;
    _lapse?.cancel();
    setState(() {
      _session = null;
      _notice = null;
    });
    // A sign-in is ended on the node for every process; a key is only forgotten here.
    if (session != null && session.signedIn) session.api.signOut().catchError((Object _) {});
  }

  @override
  Widget build(BuildContext context) {
    final session = _session;
    return MaterialApp(
      title: strings.appName,
      theme: ThemeData(colorSchemeSeed: Colors.teal),
      darkTheme: ThemeData(colorSchemeSeed: Colors.teal, brightness: Brightness.dark),
      home: session == null
          ? NodeSignIn(
              key: ValueKey(_notice),
              onSignedIn: _signedIn,
              onUnauthorized: _ended,
              notice: _notice,
              node: _base,
              makeApi: widget.makeApi ?? httpApi,
              signIn: widget.signIn ?? signInWithPassword,
            )
          : CatalogHome(
              key: ObjectKey(session),
              api: session.api,
              layout: _layout,
              registry: widget.registry ?? TargetRegistry.standard(),
              onSignOut: _signOut,
            ),
    );
  }
}

/// The node's catalog: everything, then a section per library.
class CatalogHome extends StatefulWidget {
  const CatalogHome({super.key, required this.api, required this.layout, required this.registry, this.onSignOut});

  final AreytoApi api;
  final LayoutStore layout;
  final TargetRegistry registry;
  final VoidCallback? onSignOut;

  @override
  State<CatalogHome> createState() => _CatalogHomeState();
}

class _CatalogHomeState extends State<CatalogHome> {
  List<LibraryInfo> _libraries = const [];

  /// The node's types, asked once for the session (this widget lives as long as one) and shared by every section.
  late final Future<Catalog> _types = describedTypes(widget.api);
  Catalog? _catalog;

  @override
  void initState() {
    super.initState();
    widget.api.libraries().then((l) {
      if (mounted) setState(() => _libraries = l);
    }, onError: (Object _) {});
    _types.then((c) {
      if (mounted) setState(() => _catalog = c);
    }, onError: (Object _) {});
  }

  Future<void> _open(Item item) => Navigator.of(context).push(
    MaterialPageRoute<void>(
      builder: (_) => ItemPage(item: item, api: widget.api, registry: widget.registry, catalog: _catalog),
    ),
  );

  ShellSection _section(String id, String title, IconData icon, String query) => ShellSection(
    id: id,
    title: title,
    icon: icon,
    builder: (_) =>
        LibrarySection(api: widget.api, layout: widget.layout, section: id, query: query, types: _types, onOpen: _open),
  );

  @override
  Widget build(BuildContext context) => ScaffoldShell(
    title: strings.appName,
    actions: [
      if (widget.onSignOut != null)
        IconButton(tooltip: strings.signOut, icon: const Icon(Icons.logout), onPressed: widget.onSignOut),
    ],
    sections: [
      _section('all', strings.everything, Icons.apps, ''),
      for (final l in _libraries) _section('library:${l.id}', l.name, Icons.collections_bookmark_outlined, l.query),
    ],
  );
}
