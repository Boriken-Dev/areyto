// The page `tool/browser_test/secret.mjs` drives (the test app opened with `?secret`): secrets to reveal and copy, a copy of the app's own
// and a window with the same. The script finds them as a screen reader does.
import 'dart:async';

import 'package:caney/caney.dart';
import 'package:flutter/semantics.dart';
import 'package:material_ui/material_ui.dart';

final secretMode = Uri.base.queryParameters.containsKey('secret');

Widget secretPage() {
  SemanticsBinding.instance.ensureSemantics();
  return const _App(where: 'page');
}

class _App extends StatelessWidget {
  const _App({required this.where});

  final String where;

  @override
  Widget build(BuildContext context) => MaterialApp(
    debugShowCheckedModeBanner: false,
    theme: ThemeData(colorSchemeSeed: Colors.teal),
    home: Material(
      child: Builder(
        builder: (context) => Column(
          crossAxisAlignment: CrossAxisAlignment.start,
          children: [
            for (final (name, value, clearAfter) in [
              ('Password', 'hunter2-$where', const Duration(seconds: 3)),
              ('Kept', 'hunter2-kept', null),
              ('Locked', null, null),
            ])
              SecretText(
                id: name,
                name: name,
                hideAfter: const Duration(seconds: 4),
                clearAfter: clearAfter,
                // Longer than the click's own turn.
                fetch: () => Future.delayed(
                  const Duration(milliseconds: 300),
                  () => value,
                ),
              ),
            TextButton(
              onPressed: () => unawaited(
                writeClipboard(
                  context,
                  const ClipboardOffer(text: ClipValue('the app\'s own')),
                ),
              ),
              child: const Text('Copy other'),
            ),
            TextButton(
              onPressed: () => AppWindows.of(context).open(
                WindowRequest(
                  kind: 'secret',
                  title: 'secret',
                  size: const Size(500, 400),
                  builder: (_) => const _App(where: 'window'),
                ),
              ),
              child: const Text('Open window'),
            ),
          ],
        ),
      ),
    ),
  );
}
