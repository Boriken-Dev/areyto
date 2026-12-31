// A key just made, shown the one time it can be.

import 'package:caney/shell.dart' show ShellDialog, showShellDialog;
import 'package:caney/window_files.dart' show copyText;
import 'package:material_ui/material_ui.dart';

import '../strings.dart';

Future<void> showNewKey(BuildContext context, String key) => showShellDialog<void>(
  context,
  builder: (dialog) => ShellDialog(
    title: strings.keyMade,
    body: Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      mainAxisSize: MainAxisSize.min,
      children: [
        Text(strings.keyShownOnce),
        const SizedBox(height: 12),
        SelectableText(key, key: const ValueKey('new-key')),
      ],
    ),
    actions: [
      TextButton(onPressed: () => copyText(dialog, key), child: Text(strings.copy)),
      FilledButton(
        key: const ValueKey('key-done'),
        onPressed: () => Navigator.of(dialog).pop(),
        child: Text(strings.done),
      ),
    ],
  ),
);
