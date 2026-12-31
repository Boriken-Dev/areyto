// The server's settings, a part loaded when first opened: the sections beside the one chosen where both have room, else
// one over the other.

import 'package:caney/shell.dart' show EmptyState, ListDetail, SplitPart;
import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../routes.dart';
import '../strings.dart';
import 'extensions.dart';
import 'forms.dart';
import 'libraries.dart';
import 'node.dart';
import 'people.dart';
import 'server.dart';

class SettingsPage extends StatefulWidget {
  const SettingsPage({
    super.key,
    required this.api,
    required this.route,
    required this.onRoute,
    this.onLibraries,
    this.now = DateTime.now,
  });

  final AreytoApi api;

  /// What of the settings is shown.
  final SettingsRoute route;
  final ValueChanged<SettingsRoute> onRoute;

  /// Told when a library was added, renamed or removed, or a scan of one ended.
  final VoidCallback? onLibraries;
  final DateTime Function() now;

  @override
  State<SettingsPage> createState() => _SettingsPageState();
}

class _SettingsPageState extends State<SettingsPage> {
  late final SettingsNode _node = SettingsNode(widget.api);
  late Future<void> _forms = formsReady();

  static const Map<String, IconData> _icons = {
    SettingsRoute.libraries: Icons.inventory_2_outlined,
    SettingsRoute.extensions: Icons.extension_outlined,
    SettingsRoute.people: Icons.people_outline,
    SettingsRoute.server: Icons.dns_outlined,
  };

  String _title(String section) => switch (section) {
    SettingsRoute.extensions => strings.extensions,
    SettingsRoute.people => strings.people,
    SettingsRoute.server => strings.server,
    _ => strings.libraries,
  };

  Widget _section(String section) => switch (section) {
    SettingsRoute.server => ServerSettings(node: _node, now: widget.now),
    SettingsRoute.people => PeopleSettings(
      node: _node,
      chosen: widget.route.id,
      onChoose: (id) => widget.onRoute(SettingsRoute(SettingsRoute.people, id)),
    ),
    SettingsRoute.extensions => ExtensionsSettings(
      node: _node,
      chosen: widget.route.id,
      onChoose: (id) => widget.onRoute(SettingsRoute(SettingsRoute.extensions, id)),
    ),
    _ => LibrariesSettings(
      node: _node,
      chosen: widget.route.id,
      onChoose: (id) => widget.onRoute(SettingsRoute(SettingsRoute.libraries, id)),
      onChanged: widget.onLibraries,
      now: widget.now,
    ),
  };

  @override
  Widget build(BuildContext context) {
    final section = widget.route.section;
    return Scaffold(
      appBar: AppBar(title: Text(strings.settings)),
      body: FutureBuilder<void>(
        future: _forms,
        builder: (context, ready) {
          if (ready.connectionState != ConnectionState.done) {
            return Center(child: CircularProgressIndicator(semanticsLabel: strings.loading));
          }
          if (ready.hasError) {
            return EmptyState(
              title: strings.formsNotLoaded,
              problem: true,
              actions: [
                FilledButton(
                  key: const ValueKey('try-again'),
                  onPressed: () => setState(() => _forms = formsReady()),
                  child: Text(strings.tryAgain),
                ),
              ],
            );
          }
          return ListDetail(
            list: ListView(
              children: [
                for (final MapEntry(key: id, value: icon) in _icons.entries)
                  ListTile(
                    key: ValueKey('settings-$id'),
                    leading: Icon(icon),
                    title: Text(_title(id)),
                    selected: id == section,
                    onTap: () => widget.onRoute(SettingsRoute(id)),
                  ),
              ],
            ),
            detail: section == null ? null : KeyedSubtree(key: ValueKey(section), child: _section(section)),
            onClose: () => widget.onRoute(const SettingsRoute()),
            empty: Center(child: Text(strings.chooseSection)),
            sized: SplitPart.first,
            size: 220,
            listMin: 180,
            detailMin: 420,
          );
        },
      ),
    );
  }
}
