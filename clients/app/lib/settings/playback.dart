// What the person prefers about playing, kept with their account: the players' own settings, drawn by their schema.

import 'package:caney/shell.dart' show EmptyState;
import 'package:caney_forms/caney_forms.dart';
import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../players/settings.dart';
import '../strings.dart';
import 'forms.dart';
import 'node.dart';

class PlaybackSettings extends StatefulWidget {
  const PlaybackSettings({super.key, required this.api});

  final AreytoApi api;

  @override
  State<PlaybackSettings> createState() => _PlaybackSettingsState();
}

class _PlaybackSettingsState extends State<PlaybackSettings> {
  static const String _path = '/api/v1/account/settings';

  final Map<String, Object?> _schema = playSettingsSchema();
  FormModel? _draft;

  /// The account's whole record, of which this page writes what its schema names.
  Map<Object?, Object?> _record = const {};
  String? _failed;

  @override
  void initState() {
    super.initState();
    _read();
  }

  @override
  void dispose() {
    _draft?.dispose();
    super.dispose();
  }

  Future<void> _read() async {
    setState(() => _failed = null);
    try {
      final answer = await widget.api.send('GET', _path);
      if (!mounted) return;
      setState(() {
        _record = answer is Map ? answer : const {};
        _draft = draftOf(FormAnswer(schema: _schema), value: _record);
      });
    } on ApiRefusal catch (e) {
      if (mounted && !e.unauthorized) setState(() => _failed = e.message);
    }
  }

  Future<Map<String, String>?> _save(FormModel draft) async {
    final named = _schema['properties']! as Map<String, Object?>;
    final record = <String, Object?>{
      for (final MapEntry(:key, :value) in _record.entries)
        if (!named.containsKey(key)) '$key': value,
      ...valueOf(draft),
    };
    try {
      await widget.api.send('PUT', _path, body: record);
    } on ApiRefusal catch (e) {
      return refusedAt(draft, e);
    }
    _record = record;
    if (mounted) ScaffoldMessenger.maybeOf(context)?.showSnackBar(SnackBar(content: Text(strings.saved)));
    return const {};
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
    final draft = _draft;
    if (draft == null) return Center(child: CircularProgressIndicator(semanticsLabel: strings.loading));
    return ListView(
      key: const ValueKey('playback-page'),
      padding: const EdgeInsets.all(16),
      children: [CaneyForm(model: draft, saveLabel: strings.save, onSave: _save)],
    );
  }
}
