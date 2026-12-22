import 'dart:async';

import 'package:material_ui/material_ui.dart';

import 'api/api.dart';
import 'api/http_api.dart';
import 'api/models.dart';
import 'layout_store.dart';
import 'deferred.dart';
import 'player/player_page.dart' deferred as player;
import 'sections/home.dart';
import 'sections/item.dart';
import 'sections/library.dart';
import 'sections/search.dart';
import 'shell/scaffold_shell.dart';
import 'sign_in.dart';
import 'strings.dart';
import 'targets/picture.dart';
import 'targets/registry.dart';
import 'theme.dart';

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
  final LayoutStore _layout = LayoutStore.lasting();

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
      debugShowCheckedModeBanner: false,
      theme: mediaTheme(),
      themeMode: ThemeMode.dark,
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

/// The node's catalog: the home, everything, then a section per library; search one tap away from each.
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
  bool _listed = false;
  final GlobalKey<State<ScaffoldShell>> _shell = GlobalKey();

  /// The node's types, asked once for the session (this widget lives as long as one) and shared by every section.
  late final Future<Catalog> _types = describedTypes(widget.api);
  Catalog? _catalog;

  @override
  void initState() {
    super.initState();
    widget.api.libraries().then(
      (l) {
        if (mounted) {
          setState(() {
            _libraries = l;
            _listed = true;
          });
        }
      },
      onError: (Object _) {
        if (mounted) setState(() => _listed = true);
      },
    );
    _types.then((c) {
      if (mounted) setState(() => _catalog = c);
    }, onError: (Object _) {});
  }

  /// Opens [item]: a still straight in the viewer, stepping through the stills of [among]; anything else on its page.
  Future<void> _open(Item item, {List<Item> among = const []}) => showsStill(item)
      ? _play(item, among: among)
      : Navigator.of(context).push(
          MaterialPageRoute<void>(
            builder: (_) => ItemPage(
              item: item,
              api: widget.api,
              registry: widget.registry,
              catalog: _catalog,
              onSearch: _search,
              onOpen: _open,
            ),
          ),
        );

  Future<void> _play(Item item, {List<Item> among = const []}) => Navigator.of(context).push(
    MaterialPageRoute<void>(
      fullscreenDialog: true,
      builder: (_) => DeferredView(
        name: 'player',
        page: true,
        load: player.loadLibrary,
        builder: (_) => player.PlayerPage(item: item, api: widget.api, registry: widget.registry, set: among),
      ),
    ),
  );

  void _search() => Navigator.of(context).push(
    MaterialPageRoute<void>(
      builder: (_) => SearchPage(api: widget.api, types: _types, onOpen: _open),
    ),
  );

  ShellSection _section(String id, String title, IconData icon, String query) => ShellSection(
    id: id,
    title: title,
    icon: icon,
    builder: (_) => LibrarySection(
      api: widget.api,
      layout: widget.layout,
      section: id,
      title: title,
      query: query,
      types: _types,
      onOpen: _open,
    ),
  );

  @override
  Widget build(BuildContext context) => ScaffoldShell(
    key: _shell,
    title: strings.appName,
    layout: widget.layout,
    expandLabel: strings.expandRail,
    collapseLabel: strings.collapseRail,
    primary: ShellAction(key: const ValueKey('search'), title: strings.search, icon: Icons.search, onPressed: _search),
    actions: [
      if (widget.onSignOut != null)
        ShellAction(title: strings.signOut, icon: Icons.logout, onPressed: widget.onSignOut!),
    ],
    sections: [
      ShellSection(
        id: 'home',
        title: strings.home,
        icon: Icons.home_outlined,
        selectedIcon: Icons.home_rounded,
        builder: (_) => _listed
            ? HomeSection(
                key: ValueKey(_libraries),
                api: widget.api,
                libraries: _libraries,
                types: _types,
                onOpen: _open,
                onPlay: _play,
              )
            : const SizedBox(),
      ),
      _section('all', strings.everything, Icons.apps, ''),
      for (final l in _libraries) _section('library:${l.id}', l.name, Icons.video_library_outlined, l.query),
    ],
  );
}
