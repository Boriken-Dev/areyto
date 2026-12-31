// The extensions: every provider the node loaded, whether it is on and why not, and its settings by its own form.

import 'package:caney/shell.dart' show EmptyState, ListDetail;
import 'package:caney_forms/caney_forms.dart';
import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../strings.dart';
import 'forms.dart';
import 'node.dart';
import 'source_form.dart' show sourceKind;

class ExtensionsSettings extends StatefulWidget {
  const ExtensionsSettings({super.key, required this.node, required this.chosen, required this.onChoose});

  final SettingsNode node;

  /// The extension whose page is shown, by id.
  final String? chosen;
  final ValueChanged<String?> onChoose;

  @override
  State<ExtensionsSettings> createState() => _ExtensionsSettingsState();
}

String _purpose(Plugin plugin) => {for (final kind in plugin.kinds) strings.extensionKind(kind)}.join(', ');

String _state(Plugin plugin) => switch (plugin) {
  Plugin(unavailable: _?) => strings.cannotRunHere,
  Plugin(off: _?) => strings.turnedOff,
  _ => strings.turnedOn,
};

class _ExtensionsSettingsState extends State<ExtensionsSettings> {
  List<Plugin>? _plugins;
  String? _failed;

  @override
  void initState() {
    super.initState();
    _read();
  }

  Future<void> _read() async {
    try {
      final plugins = await widget.node.plugins();
      plugins.sort((a, b) => a.name.toLowerCase().compareTo(b.name.toLowerCase()));
      if (!mounted) return;
      setState(() {
        _failed = null;
        _plugins = plugins;
      });
    } on ApiRefusal catch (e) {
      if (mounted && !e.unauthorized) setState(() => _failed = e.message);
    }
  }

  @override
  Widget build(BuildContext context) {
    if (_failed case final why?) {
      return EmptyState(
        title: strings.couldNotRead,
        body: why,
        problem: true,
        actions: [FilledButton(key: const ValueKey('try-again'), onPressed: _read, child: Text(strings.tryAgain))],
      );
    }
    final plugins = _plugins;
    if (plugins == null) return Center(child: CircularProgressIndicator(semanticsLabel: strings.loading));
    final chosen = plugins.where((p) => p.id == widget.chosen).firstOrNull;
    return ListDetail(
      list: ListView(
        children: [
          if (plugins.isEmpty) Padding(padding: const EdgeInsets.all(16), child: Text(strings.noExtensions)),
          for (final plugin in plugins)
            ListTile(
              key: ValueKey('extension-${plugin.id}'),
              title: Text(plugin.name),
              subtitle: Text([_purpose(plugin), _state(plugin)].join(' · ')),
              selected: plugin.id == widget.chosen,
              onTap: () => widget.onChoose(plugin.id),
            ),
        ],
      ),
      detail: chosen == null
          ? null
          : _ExtensionPage(key: ValueKey('page-${chosen.id}'), node: widget.node, plugin: chosen, onSaved: _read),
      onClose: () => widget.onChoose(null),
      empty: Center(child: Text(strings.chooseExtension)),
      size: 420,
      listMin: 260,
      detailMin: 380,
    );
  }
}

class _ExtensionPage extends StatefulWidget {
  const _ExtensionPage({super.key, required this.node, required this.plugin, required this.onSaved});

  final SettingsNode node;
  final Plugin plugin;
  final Future<void> Function() onSaved;

  @override
  State<_ExtensionPage> createState() => _ExtensionPageState();
}

class _ExtensionPageState extends State<_ExtensionPage> {
  FormModel? _draft;
  bool _answered = false;
  String? _failed;

  /// Whether it only reads files: what it is told is each folder's own then.
  bool get _perFolder => widget.plugin.kinds.length == 1 && widget.plugin.kinds.contains(sourceKind);

  @override
  void initState() {
    super.initState();
    if (!_perFolder) _read();
  }

  @override
  void dispose() {
    _draft?.dispose();
    super.dispose();
  }

  Future<void> _read() async {
    setState(() => _failed = null);
    try {
      final form = await widget.node.providerForm(widget.plugin.id);
      if (!mounted) return;
      setState(() {
        _answered = true;
        _draft = form.schema == null ? null : draftOf(form, value: form.settings);
      });
    } on ApiRefusal catch (e) {
      if (mounted && !e.unauthorized) setState(() => _failed = e.message);
    }
  }

  Future<Map<String, String>?> _save(FormModel draft) async {
    try {
      await widget.node.putProvider(widget.plugin.id, valueOf(draft));
    } on ApiRefusal catch (e) {
      return refusedAt(draft, e);
    }
    await widget.onSaved();
    return const {};
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final plugin = widget.plugin;
    final why = plugin.unavailable ?? plugin.off;
    return ListView(
      key: const ValueKey('extension-page'),
      padding: const EdgeInsets.all(16),
      children: [
        Text(plugin.name, style: theme.textTheme.headlineSmall),
        Text(_purpose(plugin)),
        const SizedBox(height: 8),
        Text(_state(plugin), key: const ValueKey('extension-state')),
        if (why != null) Text(why, key: const ValueKey('extension-why')),
        const SizedBox(height: 16),
        if (_perFolder)
          Text(strings.setPerFolder)
        else if (_failed case final failed?) ...[
          Text(failed),
          TextButton(onPressed: _read, child: Text(strings.tryAgain)),
        ] else if (_draft case final draft?)
          CaneyForm(model: draft, placeholder: hidden, saveLabel: strings.save, onSave: _save)
        else if (_answered)
          Text(strings.noSettings)
        else
          Center(child: CircularProgressIndicator(semanticsLabel: strings.loading)),
      ],
    );
  }
}
