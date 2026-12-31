// Settings, a part loaded when first opened: the sections beside the one chosen where both have room, else one over the
// other. The person's own sections come first, then the server's under a heading of their own.

import 'package:caney/shell.dart' show EmptyState, ListDetail, SplitPart;
import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../routes.dart';
import '../strings.dart';
import 'devices.dart';
import 'extensions.dart';
import 'forms.dart';
import 'hidden.dart';
import 'libraries.dart';
import 'node.dart';
import 'people.dart';
import 'playback.dart';
import 'server.dart';
import 'you.dart';

class SettingsPage extends StatefulWidget {
  const SettingsPage({
    super.key,
    required this.api,
    required this.route,
    required this.onRoute,
    this.manages = false,
    this.onLibraries,
    this.onShown,
    this.onSignOut,
    this.now = DateTime.now,
  });

  final AreytoApi api;

  /// What of the settings is shown.
  final SettingsRoute route;
  final ValueChanged<SettingsRoute> onRoute;

  /// Whether the account may set the server up, and so is offered its sections.
  final bool manages;

  /// Signs this device out, as the account's menu does.
  final VoidCallback? onSignOut;

  /// Told when a library was added, renamed or removed, or a scan of one ended.
  final VoidCallback? onLibraries;

  /// Told when an item the person hid was shown again.
  final VoidCallback? onShown;
  final DateTime Function() now;

  @override
  State<SettingsPage> createState() => _SettingsPageState();
}

class _SettingsPageState extends State<SettingsPage> {
  late final SettingsNode _node = SettingsNode(widget.api);
  late Future<void> _forms = formsReady();

  static const Map<String, IconData> _icons = {
    SettingsRoute.you: Icons.person_outline,
    SettingsRoute.devices: Icons.devices,
    SettingsRoute.playback: Icons.play_circle_outline,
    SettingsRoute.hidden: Icons.visibility_off_outlined,
    SettingsRoute.libraries: Icons.inventory_2_outlined,
    SettingsRoute.extensions: Icons.extension_outlined,
    SettingsRoute.people: Icons.people_outline,
    SettingsRoute.server: Icons.dns_outlined,
  };

  String _title(String section) => switch (section) {
    SettingsRoute.you => strings.you,
    SettingsRoute.devices => strings.devices,
    SettingsRoute.playback => strings.playback,
    SettingsRoute.hidden => strings.hiddenMark,
    SettingsRoute.extensions => strings.extensions,
    SettingsRoute.people => strings.people,
    SettingsRoute.server => strings.server,
    _ => strings.libraries,
  };

  /// The sections that draw a form, which wait for the module forms are checked by.
  static const Set<String> _formed = {SettingsRoute.playback, SettingsRoute.libraries, SettingsRoute.extensions};

  Widget _whenFormed(Widget Function() child) => FutureBuilder<void>(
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
      return child();
    },
  );

  Widget _section(String section) => switch (section) {
    SettingsRoute.you => YouSettings(api: widget.api),
    SettingsRoute.devices => DevicesSettings(api: widget.api, onSignOut: widget.onSignOut, now: widget.now),
    SettingsRoute.playback => PlaybackSettings(api: widget.api),
    SettingsRoute.hidden => HiddenSettings(api: widget.api, onShown: widget.onShown),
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

  Widget _row(String id) => ListTile(
    key: ValueKey('settings-$id'),
    leading: Icon(_icons[id]),
    title: Text(_title(id)),
    selected: id == widget.route.section,
    onTap: () => widget.onRoute(SettingsRoute(id)),
  );

  @override
  Widget build(BuildContext context) {
    final section = widget.route.section;
    return Scaffold(
      appBar: AppBar(title: Text(strings.settings)),
      body: ListDetail(
        list: ListView(
          children: [
            for (final id in SettingsRoute.own) _row(id),
            if (widget.manages) ...[
              const Divider(),
              Padding(
                padding: const EdgeInsets.fromLTRB(16, 8, 16, 4),
                child: Semantics(
                  header: true,
                  child: Text(strings.thisServer, style: Theme.of(context).textTheme.titleSmall),
                ),
              ),
              for (final id in SettingsRoute.ofServer) _row(id),
            ],
          ],
        ),
        detail: section == null
            ? null
            : KeyedSubtree(
                key: ValueKey(section),
                child: _formed.contains(section) ? _whenFormed(() => _section(section)) : _section(section),
              ),
        onClose: () => widget.onRoute(const SettingsRoute()),
        empty: Center(child: Text(strings.chooseSection)),
        sized: SplitPart.first,
        size: 220,
        listMin: 180,
        detailMin: 420,
      ),
    );
  }
}
