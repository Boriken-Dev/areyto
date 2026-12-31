// The libraries: each with how many items it has and how its last scan went, and a library's page: its folders, its
// scans, its name and settings.

import 'dart:async';

import 'package:caney/shell.dart' show EmptyState, ListDetail, SettingsGroup, SettingsRow, confirmRemoval;
import 'package:caney_forms/caney_forms.dart';
import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../strings.dart';
import 'forms.dart';
import 'node.dart';
import 'source_form.dart';

/// How often a library being scanned is asked how it is.
const Duration scanPoll = Duration(seconds: 2);

/// The most missing files named on a library's page.
const int missingNamed = 5;

/// A library's id, from the name a person gave it.
String libraryId(String name, Iterable<String> taken) {
  final said = name.toLowerCase().replaceAll(RegExp('[^a-z0-9]+'), '-').replaceAll(RegExp(r'^-+|-+$'), '');
  return freeId(said.isEmpty ? 'library' : said, taken);
}

/// [base], or the first of `base-2`, `base-3`, ... that is not [taken].
String freeId(String base, Iterable<String> taken) {
  var id = base;
  for (var n = 2; taken.contains(id); n++) {
    id = '$base-$n';
  }
  return id;
}

/// What a folder is called: the words of its settings, which say where it is.
String folderName(String id, Source source) {
  final words = [
    if (source.settings case final Map<Object?, Object?> settings)
      for (final value in settings.values)
        if (value is String && value.isNotEmpty && value != hidden) value,
  ];
  return words.isEmpty ? id : words.join(' · ');
}

String _idOf(Record library) => '${library['id']}';

String _nameOf(Record library) => switch (library['name']) {
  final String name when name.isNotEmpty => name,
  _ => _idOf(library),
};

List<String> _sourcesOf(Record library) => [
  if (library['sources'] case final List<Object?> sources)
    for (final id in sources) '$id',
];

class LibrariesSettings extends StatefulWidget {
  const LibrariesSettings({
    super.key,
    required this.node,
    required this.chosen,
    required this.onChoose,
    this.onChanged,
    this.now = DateTime.now,
  });

  final SettingsNode node;

  /// The library whose page is shown, by id.
  final String? chosen;
  final ValueChanged<String?> onChoose;

  /// Told when the libraries, or what one holds, changed.
  final VoidCallback? onChanged;
  final DateTime Function() now;

  @override
  State<LibrariesSettings> createState() => _LibrariesSettingsState();
}

class _LibrariesSettingsState extends State<LibrariesSettings> {
  List<Record>? _libraries;
  Map<String, Source> _sources = const {};
  final Map<String, int> _counts = {};
  final Map<String, Scans> _scans = {};
  String? _failed;
  Timer? _poll;

  SettingsNode get _node => widget.node;

  @override
  void initState() {
    super.initState();
    _read();
  }

  @override
  void dispose() {
    _poll?.cancel();
    super.dispose();
  }

  Future<void> _read() async {
    try {
      final libraries = await _node.libraries();
      final sources = await _node.sources();
      if (!mounted) return;
      setState(() {
        _failed = null;
        _libraries = libraries;
        _sources = sources;
      });
      await Future.wait([for (final library in libraries) _status(_idOf(library))]);
    } on ApiRefusal catch (e) {
      if (mounted && !e.unauthorized) setState(() => _failed = e.message);
    }
  }

  /// Reads how the library of [id] stands, and asks again while it is being scanned.
  Future<void> _status(String id) async {
    try {
      final scans = await _node.scans(id);
      final count = await _node.itemCount(id);
      if (!mounted) return;
      final ended = (_scans[id]?.scanning ?? false) && !scans.scanning;
      setState(() {
        _scans[id] = scans;
        _counts[id] = count;
      });
      if (ended) widget.onChanged?.call();
    } on ApiRefusal {
      // Asked again by the next look; a library removed meanwhile is gone from the list then.
    }
    if (mounted) _watch();
  }

  void _watch() {
    if (_poll != null || !_scans.values.any((s) => s.scanning)) return;
    _poll = Timer(scanPoll, () {
      _poll = null;
      for (final MapEntry(:key, :value) in _scans.entries.toList()) {
        if (value.scanning) unawaited(_status(key));
      }
    });
  }

  void _say(String words) => ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(words)));

  Future<void> _scan(String id, {bool full = false}) async {
    try {
      await _node.scan(id, full: full);
    } on ApiRefusal catch (e) {
      if (mounted && !e.unauthorized) _say(strings.notStarted(e.message));
      return;
    }
    if (mounted) await _status(id);
  }

  Future<void> _changed([String? scan]) async {
    await _read();
    widget.onChanged?.call();
    if (scan != null && mounted) await _scan(scan);
  }

  Future<void> _add() async {
    String? added;
    final saved = await showSourceForm(
      context,
      node: _node,
      title: strings.addLibrary,
      named: true,
      saveLabel: strings.add,
      save: (name, source) async {
        final libraries = await _node.libraries();
        final sources = await _node.sources();
        final id = libraryId(name, libraries.map(_idOf));
        final sourceId = freeId(id, sources.keys);
        await _node.putSource(sourceId, source);
        try {
          await _node.putLibrary(id, {
            'id': id,
            'name': name,
            'sources': [sourceId],
          });
        } on ApiRefusal {
          await _node.removeSource(sourceId);
          rethrow;
        }
        added = id;
      },
    );
    if (!saved || !mounted) return;
    await _changed(added);
    if (mounted) widget.onChoose(added);
  }

  Future<void> _addFolder(Record library) async {
    final id = _idOf(library);
    final saved = await showSourceForm(
      context,
      node: _node,
      title: strings.addFolder,
      saveLabel: strings.add,
      save: (_, source) async {
        final sourceId = freeId(id, (await _node.sources()).keys);
        await _node.putSource(sourceId, source);
        try {
          await _node.putLibrary(id, {
            ...library,
            'sources': [..._sourcesOf(library), sourceId],
          });
        } on ApiRefusal {
          await _node.removeSource(sourceId);
          rethrow;
        }
      },
    );
    if (saved && mounted) await _changed(id);
  }

  Future<void> _changeFolder(Record library, String sourceId, Source source) async {
    final saved = await showSourceForm(
      context,
      node: _node,
      title: strings.changeFolder,
      source: source,
      save: (_, changed) => _node.putSource(sourceId, changed),
    );
    if (saved && mounted) await _changed(_idOf(library));
  }

  /// A source another library still reads stays.
  Future<void> _dropSource(String id) async {
    try {
      await _node.removeSource(id);
    } on ApiRefusal catch (e) {
      if (e.status != 409 && e.status != 404) rethrow;
    }
  }

  Future<void> _removeFolder(Record library, String sourceId, String name) async {
    if (!await confirmRemoval(
          context,
          title: strings.removeFolderAsk(name),
          body: strings.removeFolderBody,
          action: strings.removeFolder,
        ) ||
        !mounted) {
      return;
    }
    try {
      await _node.putLibrary(_idOf(library), {
        ...library,
        'sources': [
          for (final id in _sourcesOf(library))
            if (id != sourceId) id,
        ],
      });
      await _dropSource(sourceId);
    } on ApiRefusal catch (e) {
      if (mounted && !e.unauthorized) _say(strings.notRemoved(e.message));
    }
    if (mounted) await _changed();
  }

  Future<void> _remove(Record library) async {
    final id = _idOf(library);
    final int count;
    try {
      count = await _node.itemCount(id);
    } on ApiRefusal catch (e) {
      if (mounted && !e.unauthorized) _say(strings.notRemoved(e.message));
      return;
    }
    if (!mounted ||
        !await confirmRemoval(
          context,
          title: strings.removeLibraryAsk(_nameOf(library)),
          body: strings.removeLibraryBody(count),
          action: strings.removeLibrary,
        ) ||
        !mounted) {
      return;
    }
    try {
      await _node.removeLibrary(id);
      for (final source in _sourcesOf(library)) {
        await _dropSource(source);
      }
    } on ApiRefusal catch (e) {
      if (mounted && !e.unauthorized) _say(strings.notRemoved(e.message));
      return;
    }
    if (!mounted) return;
    widget.onChoose(null);
    _scans.remove(id);
    await _changed();
  }

  /// One line on how the last scan went.
  String _scanLine(Scans? scans) => switch (scans) {
    null => strings.loading,
    Scans(scanning: true) => strings.scanningNow,
    Scans(last: null) => strings.notScanned,
    Scans(:final last?) when last.error != null => strings.scanFailed(strings.when(last.at, now: widget.now())),
    Scans(:final last?) => strings.scanned(strings.when(last.at, now: widget.now())),
  };

  Widget _list(List<Record> libraries) => ListView(
    children: [
      Padding(
        padding: const EdgeInsets.fromLTRB(16, 12, 16, 8),
        child: Align(
          alignment: AlignmentDirectional.centerStart,
          child: FilledButton.icon(
            key: const ValueKey('add-library'),
            onPressed: _add,
            icon: const Icon(Icons.add),
            label: Text(strings.addLibrary),
          ),
        ),
      ),
      if (libraries.isEmpty) Padding(padding: const EdgeInsets.all(16), child: Text(strings.noLibraries)),
      for (final library in libraries)
        ListTile(
          key: ValueKey('library-${_idOf(library)}'),
          title: Text(_nameOf(library)),
          subtitle: Text(
            [
              if (_counts[_idOf(library)] case final n?) strings.items(n),
              _scanLine(_scans[_idOf(library)]),
            ].join(' · '),
          ),
          selected: _idOf(library) == widget.chosen,
          onTap: () => widget.onChoose(_idOf(library)),
        ),
    ],
  );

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
    final libraries = _libraries;
    if (libraries == null) return Center(child: CircularProgressIndicator(semanticsLabel: strings.loading));
    final chosen = libraries.where((l) => _idOf(l) == widget.chosen).firstOrNull;
    return ListDetail(
      list: _list(libraries),
      detail: chosen == null
          ? null
          : _LibraryPage(
              key: ValueKey('page-${_idOf(chosen)}'),
              node: _node,
              library: chosen,
              sources: _sources,
              count: _counts[_idOf(chosen)],
              scans: _scans[_idOf(chosen)],
              scanLine: _scanLine(_scans[_idOf(chosen)]),
              onScan: (full) => _scan(_idOf(chosen), full: full),
              onAddFolder: () => _addFolder(chosen),
              onChangeFolder: (id, source) => _changeFolder(chosen, id, source),
              onRemoveFolder: (id, name) => _removeFolder(chosen, id, name),
              onSaved: _changed,
              onRemove: () => _remove(chosen),
            ),
      onClose: () => widget.onChoose(null),
      empty: Center(child: Text(strings.chooseLibrary)),
      size: 560,
      listMin: 260,
      detailMin: 380,
    );
  }
}

/// The titles of a library's own settings.
class _LibraryWords extends FormWords {
  const _LibraryWords();

  @override
  FieldText? textOf(String path, String fieldPath, FieldSchema field) => switch (strings.librarySetting(path)) {
    final title? => FieldText(title: title),
    null => null,
  };
}

class _LibraryPage extends StatefulWidget {
  const _LibraryPage({
    super.key,
    required this.node,
    required this.library,
    required this.sources,
    required this.count,
    required this.scans,
    required this.scanLine,
    required this.onScan,
    required this.onAddFolder,
    required this.onChangeFolder,
    required this.onRemoveFolder,
    required this.onSaved,
    required this.onRemove,
  });

  final SettingsNode node;
  final Record library;
  final Map<String, Source> sources;
  final int? count;
  final Scans? scans;
  final String scanLine;
  final ValueChanged<bool> onScan;
  final VoidCallback onAddFolder;
  final void Function(String id, Source source) onChangeFolder;
  final void Function(String id, String name) onRemoveFolder;
  final Future<void> Function() onSaved;
  final VoidCallback onRemove;

  @override
  State<_LibraryPage> createState() => _LibraryPageState();
}

class _LibraryPageState extends State<_LibraryPage> {
  FormModel? _draft;
  String? _failed;
  MissingFiles _missing = const MissingFiles();

  @override
  void initState() {
    super.initState();
    _read();
    _readMissing();
  }

  @override
  void didUpdateWidget(_LibraryPage old) {
    super.didUpdateWidget(old);
    if (old.scans?.last?.at != widget.scans?.last?.at) _readMissing();
  }

  @override
  void dispose() {
    _draft?.dispose();
    super.dispose();
  }

  Future<void> _read() async {
    setState(() => _failed = null);
    try {
      final form = await widget.node.familyForm('library');
      if (!mounted) return;
      setState(
        () => _draft = draftOf(
          form,
          value: widget.library,
          without: const {'id', 'sources'},
          words: const _LibraryWords(),
        ),
      );
    } on ApiRefusal catch (e) {
      if (mounted && !e.unauthorized) setState(() => _failed = e.message);
    }
  }

  Future<void> _readMissing() async {
    try {
      final missing = await widget.node.missing(_idOf(widget.library));
      if (mounted) setState(() => _missing = missing);
    } on ApiRefusal {
      // Asked again after the next scan.
    }
  }

  Future<void> _clearMissing() async {
    if (!await confirmRemoval(
          context,
          title: strings.clearMissingAsk(_missing.count),
          body: strings.clearMissingBody,
          action: strings.clearMissing,
        ) ||
        !mounted) {
      return;
    }
    try {
      await widget.node.clearMissing(_idOf(widget.library));
    } on ApiRefusal catch (e) {
      if (mounted && !e.unauthorized) {
        ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(strings.notRemoved(e.message))));
      }
      return;
    }
    await _readMissing();
    await widget.onSaved();
  }

  Future<Map<String, String>?> _save(FormModel draft) async {
    try {
      await widget.node.putLibrary(_idOf(widget.library), {
        ...valueOf(draft),
        'id': _idOf(widget.library),
        'sources': _sourcesOf(widget.library),
      });
    } on ApiRefusal catch (e) {
      return refusedAt(draft, e);
    }
    await widget.onSaved();
    return const {};
  }

  Widget _report(BuildContext context, LastScan last) {
    final theme = Theme.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        if (last.error case final why?)
          Text(why, style: TextStyle(color: theme.colorScheme.error))
        else
          Text(strings.scanCounts(last.added, last.changed, last.unchanged, last.gone)),
        if (last.unrecognised > 0) Text(strings.unrecognised(last.unrecognised)),
        if (last.jobsFailed > 0) Text(strings.jobsFailed(last.jobsFailed)),
        for (final notice in last.notices) Text(notice, style: theme.textTheme.bodySmall),
        if (last.noticeCount > last.notices.length) Text(strings.andMore(last.noticeCount - last.notices.length)),
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    final scanning = widget.scans?.scanning ?? false;
    final last = widget.scans?.last;
    final folders = _sourcesOf(widget.library);
    final theme = Theme.of(context);
    return ListView(
      key: const ValueKey('library-page'),
      padding: const EdgeInsets.all(16),
      children: [
        Text(_nameOf(widget.library), style: theme.textTheme.headlineSmall),
        if (widget.count case final n?) Text(strings.items(n)),
        const SizedBox(height: 16),
        SettingsGroup(
          title: strings.folders,
          description: folders.isEmpty ? strings.noFolders : null,
          children: [
            for (final id in folders)
              SettingsRow(
                key: ValueKey('folder-$id'),
                title: switch (widget.sources[id]) {
                  final source? => folderName(id, source),
                  null => id,
                },
                control: Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    if (widget.sources[id] case final source?)
                      IconButton(
                        key: ValueKey('change-folder-$id'),
                        tooltip: strings.changeFolder,
                        icon: const Icon(Icons.edit_outlined),
                        onPressed: () => widget.onChangeFolder(id, source),
                      ),
                    IconButton(
                      key: ValueKey('remove-folder-$id'),
                      tooltip: strings.removeFolder,
                      icon: const Icon(Icons.delete_outline),
                      onPressed: () => widget.onRemoveFolder(id, switch (widget.sources[id]) {
                        final source? => folderName(id, source),
                        null => id,
                      }),
                    ),
                  ],
                ),
              ),
            SettingsRow(
              title: strings.addFolder,
              control: IconButton(
                key: const ValueKey('add-folder'),
                tooltip: strings.addFolder,
                icon: const Icon(Icons.create_new_folder_outlined),
                onPressed: widget.onAddFolder,
              ),
            ),
          ],
        ),
        const SizedBox(height: 16),
        SettingsGroup(
          title: strings.scans,
          children: [
            SettingsRow(
              title: widget.scanLine,
              below: Column(
                crossAxisAlignment: CrossAxisAlignment.stretch,
                children: [
                  if (scanning) LinearProgressIndicator(semanticsLabel: strings.scanningNow),
                  if (!scanning && last != null) _report(context, last),
                  const SizedBox(height: 8),
                  Wrap(
                    spacing: 8,
                    runSpacing: 8,
                    children: [
                      FilledButton(
                        key: const ValueKey('scan-now'),
                        onPressed: scanning ? null : () => widget.onScan(false),
                        child: Text(strings.scanNow),
                      ),
                      OutlinedButton(
                        key: const ValueKey('whole-scan'),
                        onPressed: scanning ? null : () => widget.onScan(true),
                        child: Text(strings.wholeScan),
                      ),
                    ],
                  ),
                ],
              ),
            ),
          ],
        ),
        if (_missing.count > 0) ...[
          const SizedBox(height: 16),
          SettingsGroup(
            title: strings.missingFiles,
            children: [
              SettingsRow(
                title: strings.missingFilesSay(_missing.count),
                below: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  children: [
                    for (final name in _missing.names.take(missingNamed)) Text(name, style: theme.textTheme.bodySmall),
                    if (_missing.count > missingNamed) Text(strings.andMore(_missing.count - missingNamed)),
                    const SizedBox(height: 8),
                    OutlinedButton(
                      key: const ValueKey('clear-missing'),
                      onPressed: scanning ? null : _clearMissing,
                      child: Text(strings.clearMissing),
                    ),
                  ],
                ),
              ),
            ],
          ),
        ],
        const SizedBox(height: 16),
        Text(strings.librarySettings, style: theme.textTheme.titleMedium),
        const SizedBox(height: 8),
        if (_failed case final why?) ...[
          Text(why),
          TextButton(onPressed: _read, child: Text(strings.tryAgain)),
        ] else if (_draft case final draft?)
          CaneyForm(model: draft, placeholder: hidden, saveLabel: strings.save, onSave: _save)
        else
          Center(child: CircularProgressIndicator(semanticsLabel: strings.loading)),
        const SizedBox(height: 24),
        Align(
          alignment: AlignmentDirectional.centerStart,
          child: OutlinedButton.icon(
            key: const ValueKey('remove-library'),
            onPressed: widget.onRemove,
            icon: const Icon(Icons.delete_outline),
            label: Text(strings.removeLibrary),
          ),
        ),
      ],
    );
  }
}
