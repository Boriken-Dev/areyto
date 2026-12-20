import 'package:material_ui/material_ui.dart';

import 'api/api.dart';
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
  const AreytoApp({super.key, this.api, this.registry});

  /// A node already signed in to; the sign-in screen first when unset.
  final AreytoApi? api;
  final TargetRegistry? registry;

  @override
  State<AreytoApp> createState() => _AreytoAppState();
}

class _AreytoAppState extends State<AreytoApp> {
  late AreytoApi? _api = widget.api;
  final LayoutStore _layout = MemoryLayoutStore();

  @override
  void dispose() {
    _layout.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final api = _api;
    return MaterialApp(
      title: strings.appName,
      theme: ThemeData(colorSchemeSeed: Colors.teal),
      darkTheme: ThemeData(colorSchemeSeed: Colors.teal, brightness: Brightness.dark),
      home: api == null
          ? NodeSignIn(onSignedIn: (api) => setState(() => _api = api))
          : CatalogHome(
              api: api,
              layout: _layout,
              registry: widget.registry ?? TargetRegistry.standard(),
              onSignOut: () => setState(() => _api = null),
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
  Catalog? _catalog;

  @override
  void initState() {
    super.initState();
    widget.api.libraries().then((l) {
      if (mounted) setState(() => _libraries = l);
    }, onError: (Object _) {});
    widget.api.catalog().then((c) {
      if (mounted) setState(() => _catalog = c);
    }, onError: (Object _) {});
  }

  void _open(Item item) => Navigator.of(context).push(
    MaterialPageRoute<void>(
      builder: (_) => ItemPage(item: item, api: widget.api, registry: widget.registry, catalog: _catalog),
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
      query: query,
      catalog: _catalog,
      onOpen: _open,
    ),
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
