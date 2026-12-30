import 'package:areyto_app/deferred.dart';
import 'package:areyto_app/strings.dart';
import 'package:caney/shell.dart' show DeferredPart, ShellWordsScope;
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

void main() {
  testWidgets('a page keeps a way back until its part is here, and says in the app\'s words that it did not come', (
    tester,
  ) async {
    var tries = 0;
    final part = DeferredPart(() async {
      if (++tries == 1) throw Exception('part gone');
    });
    await tester.pumpWidget(
      MaterialApp(
        home: ShellWordsScope(
          words: const AppShellWords(),
          child: DeferredPage(part: part, builder: (_) => const Text('drawn')),
        ),
      ),
    );
    expect(find.byType(AppBar), findsOneWidget);
    await tester.pumpAndSettle();
    expect(tester.takeException(), isException, reason: 'the failure is reported');
    expect(find.byType(AppBar), findsOneWidget);
    expect(find.text(const AppShellWords().partFailed), findsOneWidget);
    expect(find.text(const AppShellWords().partUpdated), findsNothing, reason: 'only a browser has a page to reload');

    await tester.tap(find.text(const AppShellWords().tryAgain));
    await tester.pumpAndSettle();
    expect(find.text('drawn'), findsOneWidget);
    expect(find.byType(AppBar), findsNothing, reason: 'what fills the route is the part\'s own');
    expect(tries, 2);
  });
}
