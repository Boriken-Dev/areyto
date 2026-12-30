import 'package:caney/shell.dart' show EmptyState;
import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../strings.dart';

/// Why [refusal]'s reading did not come, in the app's words: its own text is an exception's or the node's.
String failureWords(ApiRefusal refusal) => switch (refusal.status) {
  0 => strings.nodeUnreachable,
  403 => strings.notAllowed,
  404 => strings.notHere,
  429 || 503 => strings.nodeBusy,
  >= 500 => strings.nodeFailed,
  _ => strings.nodeRefused,
};

/// In the place of what did not come: why, and Try again.
class LoadFailed extends StatelessWidget {
  const LoadFailed({super.key, required this.error, required this.onRetry});

  final ApiRefusal error;
  final VoidCallback onRetry;

  @override
  Widget build(BuildContext context) => EmptyState(
    icon: Icons.cloud_off_outlined,
    title: strings.didNotLoad,
    body: failureWords(error),
    problem: true,
    actions: [FilledButton(key: const ValueKey('try-again'), onPressed: onRetry, child: Text(strings.tryAgain))],
  );
}

/// A line beside what is kept shown: [words], and Try again.
class FailedLine extends StatelessWidget {
  const FailedLine({super.key, required this.words, required this.onRetry});

  final String words;
  final VoidCallback onRetry;

  @override
  Widget build(BuildContext context) => Padding(
    padding: const EdgeInsets.fromLTRB(16, 4, 8, 4),
    child: Row(
      children: [
        Expanded(child: Semantics(liveRegion: true, child: Text(words))),
        TextButton(key: const ValueKey('try-again'), onPressed: onRetry, child: Text(strings.tryAgain)),
      ],
    ),
  );
}
