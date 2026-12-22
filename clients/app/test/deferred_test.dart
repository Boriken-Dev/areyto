import 'package:areyto_app/deferred.dart';
import 'package:areyto_app/strings.dart';
import 'package:material_ui/material_ui.dart';
import 'package:flutter_test/flutter_test.dart';

void main() {
  testWidgets('a part is loaded once, however many views ask for it', (tester) async {
    var loads = 0;
    Future<void> load() async => loads++;
    Widget view() => MaterialApp(
      home: Column(
        children: [
          DeferredView(name: 'once', load: load, builder: (_) => const Text('one')),
          DeferredView(name: 'once', load: load, builder: (_) => const Text('two')),
        ],
      ),
    );
    await tester.pumpWidget(view());
    expect(find.byType(CircularProgressIndicator), findsNWidgets(2));
    await tester.pumpAndSettle();
    expect(find.text('one'), findsOneWidget);
    expect(find.text('two'), findsOneWidget);
    expect(loads, 1);
  });

  testWidgets('a failed load says so and is tried again', (tester) async {
    var tries = 0;
    Future<void> load() async {
      if (++tries == 1) throw Exception('part gone');
    }

    await tester.pumpWidget(
      MaterialApp(
        home: DeferredView(name: 'flaky', load: load, builder: (_) => const Text('drawn')),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text(strings.partFailed), findsOneWidget);
    await tester.tap(find.text(strings.retry));
    await tester.pumpAndSettle();
    expect(find.text('drawn'), findsOneWidget);
    expect(tries, 2);
  });

  testWidgets('a page keeps a way back while it loads', (tester) async {
    await tester.pumpWidget(
      MaterialApp(
        home: DeferredView(name: 'page', page: true, load: () async {}, builder: (_) => const Text('drawn')),
      ),
    );
    expect(find.byType(AppBar), findsOneWidget);
    await tester.pumpAndSettle();
    expect(find.text('drawn'), findsOneWidget);
  });
}
