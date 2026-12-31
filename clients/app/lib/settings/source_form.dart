// Where a library's files are: the form of the provider that reads them, in a dialog that adds a library (with its
// name), adds a folder to one, or changes a folder.

import 'package:caney/shell.dart' show SegmentOption, SegmentedChoice;
import 'package:caney_forms/caney_forms.dart';
import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../strings.dart';
import 'forms.dart';
import 'node.dart';

/// The kind of a provider that reads files.
const String sourceKind = 'areyto_source';

/// Opens the dialog; `true` once [save] took it. With [named], a name is asked first and given to [save].
Future<bool> showSourceForm(
  BuildContext context, {
  required SettingsNode node,
  required String title,
  required Future<void> Function(String name, Source source) save,
  Source? source,
  bool named = false,
  String? saveLabel,
}) async =>
    await showCaneyFormDialog(
      context,
      title: title,
      builder: (_) => _SourceForm(node: node, save: save, source: source, named: named, saveLabel: saveLabel),
    ) ??
    false;

class _SourceForm extends StatefulWidget {
  const _SourceForm({required this.node, required this.save, this.source, required this.named, this.saveLabel});

  final SettingsNode node;
  final Future<void> Function(String name, Source source) save;

  /// The folder being changed; none for one added.
  final Source? source;
  final bool named;
  final String? saveLabel;

  @override
  State<_SourceForm> createState() => _SourceFormState();
}

class _SourceFormState extends State<_SourceForm> {
  final TextEditingController _name = TextEditingController();
  final FocusNode _nameFocus = FocusNode();
  String? _nameError;

  /// The providers that can read files here.
  List<Plugin>? _kinds;
  String? _chosen;
  final Map<String, FormModel> _drafts = {};
  String? _failed;

  @override
  void initState() {
    super.initState();
    _read();
  }

  @override
  void dispose() {
    _name.dispose();
    _nameFocus.dispose();
    for (final draft in _drafts.values) {
      draft.dispose();
    }
    super.dispose();
  }

  Future<void> _read() async {
    setState(() => _failed = null);
    try {
      final source = widget.source;
      final kinds = source != null
          ? [Plugin(id: source.provider, name: source.provider)]
          : [
              for (final p in await widget.node.plugins())
                if (p.kinds.contains(sourceKind) && p.unavailable == null) p,
            ];
      if (!mounted) return;
      _kinds = kinds;
      if (kinds.isEmpty) {
        setState(() {});
        return;
      }
      await _choose(kinds.first.id);
    } on ApiRefusal catch (e) {
      if (mounted && !e.unauthorized) setState(() => _failed = e.message);
    }
  }

  Future<void> _choose(String id) async {
    setState(() => _chosen = id);
    if (_drafts.containsKey(id)) return;
    try {
      final answer = await widget.node.providerForm(id);
      if (!mounted) return;
      setState(
        () => _drafts.putIfAbsent(
          id,
          () => draftOf(
            answer.schema == null ? const FormAnswer(schema: _nothing) : answer,
            value: widget.source?.settings,
          ),
        ),
      );
    } on ApiRefusal catch (e) {
      if (mounted && !e.unauthorized) setState(() => _failed = e.message);
    }
  }

  /// The form of a provider that takes no settings.
  static const Map<String, Object?> _nothing = {'type': 'object', 'properties': <String, Object?>{}};

  Future<Map<String, String>?> _save(FormModel draft) async {
    final name = _name.text.trim();
    if (widget.named && name.isEmpty) {
      setState(() => _nameError = strings.nameNeeded);
      _nameFocus.requestFocus();
      return null;
    }
    final source = Source(provider: _chosen!, settings: valueOf(draft), values: widget.source?.values ?? const []);
    try {
      await widget.save(name, source);
      return const {};
    } on ApiRefusal catch (e) {
      return refusedAt(draft, e);
    }
  }

  @override
  Widget build(BuildContext context) {
    final kinds = _kinds;
    final draft = _drafts[_chosen];
    if (_failed case final why?) {
      return CaneyFormWaiting(
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Text(why),
            const SizedBox(height: 12),
            FilledButton(key: const ValueKey('try-again'), onPressed: _read, child: Text(strings.tryAgain)),
          ],
        ),
      );
    }
    if (kinds != null && kinds.isEmpty) return CaneyFormWaiting(child: Text(strings.noSourceKind));
    if (draft == null) return CaneyFormWaiting(child: CircularProgressIndicator(semanticsLabel: strings.loading));
    return CaneyForm(
      model: draft,
      placeholder: hidden,
      saveLabel: widget.saveLabel,
      above: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (widget.named)
            Padding(
              padding: const EdgeInsets.only(bottom: 12),
              child: Builder(
                builder: (context) => TextField(
                  key: const ValueKey('library-name'),
                  controller: _name,
                  focusNode: _nameFocus,
                  autofocus: true,
                  decoration: InputDecoration(labelText: strings.libraryName, errorText: _nameError),
                  onChanged: (_) {
                    if (_nameError != null) setState(() => _nameError = null);
                  },
                  onSubmitted: (_) => CaneyForm.save(context),
                ),
              ),
            ),
          if (kinds != null && kinds.length > 1)
            Padding(
              padding: const EdgeInsets.only(bottom: 12),
              child: SegmentedChoice<String>(
                label: strings.readWith,
                options: [for (final p in kinds) SegmentOption(value: p.id, label: p.name)],
                selected: _chosen!,
                onChanged: _choose,
              ),
            ),
        ],
      ),
      ownChanged: () => _name.text.isNotEmpty,
      onSave: _save,
    );
  }
}
