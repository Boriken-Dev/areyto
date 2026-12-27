import 'package:caney/shell.dart' show SelectableTextArea;
import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../strings.dart';

/// The sign-ins of the person's account, this device's first and marked, the rest latest used first; each can be ended
/// here, and all but this one at once. Ending this device's own is signing out here, which [onSignOut] does.
class DevicesPage extends StatefulWidget {
  const DevicesPage({super.key, required this.api, this.onSignOut, this.now = DateTime.now});

  final AreytoApi api;

  /// Signs this device out, as the account's menu does.
  final VoidCallback? onSignOut;

  /// What time it is, for "5 minutes ago".
  final DateTime Function() now;

  @override
  State<DevicesPage> createState() => _DevicesPageState();
}

/// [signIns] in the page's order: the current one first, then the latest used.
List<AccountSignIn> devicesInOrder(List<AccountSignIn> signIns) => [...signIns]
  ..sort((a, b) {
    if (a.current != b.current) return a.current ? -1 : 1;
    return b.used.compareTo(a.used);
  });

class _DevicesPageState extends State<DevicesPage> {
  List<AccountSignIn>? _signIns;
  Object? _failed;

  /// The sign-ins being ended, whose buttons wait meanwhile.
  final Set<String> _ending = {};

  @override
  void initState() {
    super.initState();
    _read();
  }

  Future<void> _read() async {
    setState(() => _failed = null);
    try {
      final signIns = await widget.api.signIns();
      if (mounted) setState(() => _signIns = devicesInOrder(signIns));
    } on ApiRefusal catch (e) {
      // A 401 signs the app out on its own.
      if (mounted && !e.unauthorized) setState(() => _failed = e);
    }
  }

  Future<void> _end(AccountSignIn signIn) async {
    if (signIn.current) {
      final out = widget.onSignOut;
      if (out != null) return out();
    }
    await _changing([signIn.id], () => widget.api.endSignIn(signIn.id));
  }

  Future<void> _endOthers(List<AccountSignIn> others) async {
    final sure = await showDialog<bool>(
      context: context,
      builder: (dialog) => AlertDialog(
        title: Text(strings.signOutOthers),
        content: SelectableTextArea(child: Text(strings.signOutOthersAsk(others.length))),
        actions: [
          TextButton(onPressed: () => Navigator.of(dialog).pop(false), child: Text(strings.cancel)),
          FilledButton(
            key: const ValueKey('sign-out-others-sure'),
            onPressed: () => Navigator.of(dialog).pop(true),
            child: Text(strings.signOutOthers),
          ),
        ],
      ),
    );
    if (sure != true || !mounted) return;
    await _changing([for (final o in others) o.id], widget.api.signOutOthers);
  }

  /// Runs [change] with [ids]' buttons waiting, then reads the list again; a 404 is one already ended.
  Future<void> _changing(List<String> ids, Future<void> Function() change) async {
    setState(() => _ending.addAll(ids));
    try {
      await change();
    } on ApiRefusal catch (e) {
      if (mounted && !e.unauthorized && e.status != 404) {
        ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(strings.signOutFailed)));
      }
    }
    if (!mounted) return;
    setState(() => _ending.removeAll(ids));
    await _read();
  }

  @override
  Widget build(BuildContext context) => Scaffold(
    appBar: AppBar(title: Text(strings.devices)),
    body: switch ((_signIns, _failed)) {
      (_, final Object _) => Center(
        child: Padding(
          padding: const EdgeInsets.all(24),
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              Semantics(liveRegion: true, child: Text(strings.nodeUnreachable, textAlign: TextAlign.center)),
              const SizedBox(height: 16),
              FilledButton(key: const ValueKey('try-again'), onPressed: _read, child: Text(strings.tryAgain)),
            ],
          ),
        ),
      ),
      (null, _) => Center(
        child: Semantics(
          label: strings.loading,
          child: const SizedBox.square(dimension: 28, child: CircularProgressIndicator(strokeWidth: 3)),
        ),
      ),
      (final List<AccountSignIn> signIns, _) => _list(context, signIns),
    },
  );

  Widget _list(BuildContext context, List<AccountSignIn> signIns) {
    final now = widget.now();
    final others = [
      for (final s in signIns)
        if (!s.current) s,
    ];
    final Widget? alone = switch ((signIns.isEmpty, others.isEmpty)) {
      (true, _) => Text(strings.noDevices),
      (false, true) => Text(strings.onlyThisDevice),
      _ => null,
    };
    return Align(
      alignment: Alignment.topCenter,
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 720),
        child: ListView(
          padding: const EdgeInsets.symmetric(vertical: 8),
          children: [
            for (final s in signIns) _row(context, s, now),
            if (alone != null) Padding(padding: const EdgeInsets.all(16), child: alone),
            if (others.isNotEmpty)
              Padding(
                padding: const EdgeInsets.all(16),
                child: Align(
                  alignment: AlignmentDirectional.centerStart,
                  child: FilledButton.tonalIcon(
                    key: const ValueKey('sign-out-others'),
                    onPressed: others.any((o) => _ending.contains(o.id)) ? null : () => _endOthers(others),
                    icon: const Icon(Icons.logout),
                    label: Text(strings.signOutOthers),
                  ),
                ),
              ),
          ],
        ),
      ),
    );
  }

  Widget _row(BuildContext context, AccountSignIn s, DateTime now) {
    final theme = Theme.of(context);
    final device = s.device.trim().isEmpty ? strings.unnamedDevice : s.device;
    String when(DateTime at) => strings.when(at, now: now);
    final lines = [
      strings.signedInBy(s.by),
      strings.lastUsed(when(s.used), s.usedFrom),
      strings.madeAt(when(s.made), s.madeFrom),
      if (s.ends case final ends?) strings.endsAt(when(ends)),
    ];
    return ListTile(
      key: ValueKey('sign-in:${s.id}'),
      leading: Icon(s.current ? Icons.smartphone : Icons.devices_other),
      // The device's own words: plain text, one line.
      title: Row(
        children: [
          Flexible(child: Text(device, maxLines: 1, overflow: TextOverflow.ellipsis)),
          if (s.current) ...[
            const SizedBox(width: 8),
            DecoratedBox(
              key: const ValueKey('this-device'),
              decoration: BoxDecoration(
                color: theme.colorScheme.primaryContainer,
                borderRadius: BorderRadius.circular(8),
              ),
              child: Padding(
                padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 2),
                child: Text(
                  strings.thisDevice,
                  style: theme.textTheme.labelSmall?.copyWith(color: theme.colorScheme.onPrimaryContainer),
                ),
              ),
            ),
          ],
        ],
      ),
      subtitle: Text(lines.join('\n')),
      isThreeLine: true,
      trailing: TextButton(
        key: ValueKey('end:${s.id}'),
        onPressed: _ending.contains(s.id) ? null : () => _end(s),
        child: Text(strings.signOut, semanticsLabel: strings.signOutOf(s.current ? strings.thisDevice : device)),
      ),
    );
  }
}
