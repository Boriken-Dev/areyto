// The server itself: its version and uptime, the nodes, the catalog, the jobs and why some failed, the room on its
// disks, and what areyto.cfg says, which is changed in that file and not here.

import 'package:caney/appearance.dart' show AppWords;
import 'package:caney/measures.dart';
import 'package:caney/shell.dart' show EmptyState, SettingsGroup, SettingsRow;
import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../strings.dart';
import 'node.dart';

/// What a file says, one line for each value, its path first: `server.listen = 127.0.0.1:8650`.
List<String> linesOf(Object? said, [String at = '']) => switch (said) {
  final Map<Object?, Object?> map => [
    for (final MapEntry(:key, :value) in map.entries) ...linesOf(value, at.isEmpty ? '$key' : '$at.$key'),
  ],
  final List<Object?> list when list.any((e) => e is Map || e is List) => [
    for (var i = 0; i < list.length; i++) ...linesOf(list[i], '$at[$i]'),
  ],
  final List<Object?> list => ['$at = ${list.join(', ')}'],
  _ => ['$at = $said'],
};

class ServerSettings extends StatefulWidget {
  const ServerSettings({super.key, required this.node, this.now = DateTime.now});

  final SettingsNode node;
  final DateTime Function() now;

  @override
  State<ServerSettings> createState() => _ServerSettingsState();
}

class _ServerSettingsState extends State<ServerSettings> {
  NodeServer? _server;
  String? _failed;

  @override
  void initState() {
    super.initState();
    _read();
  }

  Future<void> _read() async {
    try {
      final server = await widget.node.server();
      if (!mounted) return;
      setState(() {
        _failed = null;
        _server = server;
      });
    } on ApiRefusal catch (e) {
      if (mounted && !e.unauthorized) setState(() => _failed = e.message);
    }
  }

  Future<void> _retry([int? id]) async {
    try {
      await widget.node.retryJobs(id);
    } on ApiRefusal catch (e) {
      if (mounted && !e.unauthorized) {
        ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(e.message)));
      }
    }
    if (mounted) await _read();
  }

  Widget _nodes(NodeServer server) => SettingsGroup(
    title: strings.nodes,
    children: [
      for (final node in server.nodes)
        SettingsRow(
          title: node.id,
          description: [
            if (node.own) strings.answering,
            if (node.leader) strings.leads,
            if (node.seen case final at?) strings.seen(strings.when(at, now: widget.now())),
          ].join(' · '),
        ),
    ],
  );

  Widget _jobs(BuildContext context, NodeServer server) {
    final theme = Theme.of(context);
    final total = server.jobs['failed'] ?? 0;
    return SettingsGroup(
      title: strings.jobs,
      children: [
        for (final MapEntry(:key, :value) in server.jobs.entries)
          if (value > 0) SettingsRow(title: strings.jobState(key), description: '$value'),
        if (server.jobs.values.every((n) => n == 0)) SettingsRow(title: strings.noJobs),
        for (final job in server.failed)
          SettingsRow(
            key: ValueKey('job-${job.id}'),
            title: job.title ?? job.item,
            description: [job.task, ?job.reason].join(' · '),
            control: TextButton(
              key: ValueKey('retry-${job.id}'),
              onPressed: () => _retry(job.id),
              child: Text(strings.tryAgain),
            ),
          ),
        if (server.failed.isNotEmpty)
          SettingsRow(
            title: total > server.failed.length ? strings.andMore(total - server.failed.length) : '',
            control: OutlinedButton(
              key: const ValueKey('retry-all'),
              onPressed: _retry,
              child: Text(strings.tryAllAgain, style: theme.textTheme.labelLarge),
            ),
          ),
      ],
    );
  }

  @override
  Widget build(BuildContext context) {
    final words = AppWords.of(context);
    if (_failed case final why?) {
      return EmptyState(
        title: strings.couldNotRead,
        body: why,
        problem: true,
        actions: [FilledButton(key: const ValueKey('try-again'), onPressed: _read, child: Text(strings.tryAgain))],
      );
    }
    final server = _server;
    if (server == null) return Center(child: CircularProgressIndicator(semanticsLabel: strings.loading));
    final theme = Theme.of(context);
    final groups = [
      SettingsGroup(
        title: strings.server,
        children: [
          SettingsRow(title: strings.version, description: server.version),
          SettingsRow(title: strings.running, description: strings.upFor(server.uptime)),
        ],
      ),
      _nodes(server),
      if (server.catalog case final catalog?)
        SettingsGroup(
          title: strings.catalog,
          children: [
            SettingsRow(title: strings.catalogKind(catalog.kind), description: catalog.location),
            SettingsRow(title: strings.version, description: '${catalog.version}'),
            SettingsRow(
              title: strings.catalogSize,
              description: switch (catalog.size) {
                final size? => words.byteSize(size, thousands: true),
                null => strings.sizeUnknown,
              },
            ),
          ],
        ),
      _jobs(context, server),
      if (server.disks.isNotEmpty)
        SettingsGroup(
          title: strings.disks,
          children: [
            for (final disk in server.disks)
              SettingsRow(
                title: disk.path,
                description: switch ((disk.free, disk.total)) {
                  (final free?, final total?) => strings.freeOf(
                    words.byteSize(free, thousands: true),
                    words.byteSize(total, thousands: true),
                  ),
                  _ => strings.sizeUnknown,
                },
              ),
          ],
        ),
    ];
    return ListView(
      key: const ValueKey('server-page'),
      padding: const EdgeInsets.all(16),
      children: [
        Align(
          alignment: AlignmentDirectional.centerEnd,
          child: IconButton(
            key: const ValueKey('refresh-server'),
            tooltip: strings.readAgain,
            icon: const Icon(Icons.refresh),
            onPressed: _read,
          ),
        ),
        for (final group in groups) ...[group, const SizedBox(height: 16)],
        Text(strings.configured, style: theme.textTheme.titleMedium),
        if (server.configFile case final file?) ...[
          Text(strings.changeInFile(file)),
          const SizedBox(height: 8),
          SelectableText(
            linesOf(server.configSays).join('\n'),
            key: const ValueKey('config-says'),
            style: theme.textTheme.bodySmall?.copyWith(fontFamily: 'monospace'),
          ),
        ] else
          Text(strings.noConfigFile),
      ],
    );
  }
}
