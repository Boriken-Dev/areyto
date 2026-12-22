import 'package:areyto_app/app.dart';
import 'package:areyto_app/layout_store.dart';
import 'package:areyto_app/shell/scaffold_shell.dart';
import 'package:areyto_app/strings.dart';
import 'package:areyto_app/targets/registry.dart';
import 'package:areyto_app/theme.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/fake_api.dart';

Future<void> showAt(WidgetTester tester, Size size) async {
  tester.view.physicalSize = size;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  await tester.pumpWidget(
    MaterialApp(
      theme: mediaTheme(),
      home: CatalogHome(api: FakeApi(), layout: MemoryLayoutStore(), registry: TargetRegistry.standard()),
    ),
  );
  await tester.pumpAndSettle();
}

NavigationRail rail(WidgetTester tester) => tester.widget<NavigationRail>(find.byKey(ShellKeys.rail));

void main() {
  test('a window\'s class follows its width', () {
    expect(LayoutClass.of(390), LayoutClass.compact);
    expect(LayoutClass.of(599), LayoutClass.compact);
    expect(LayoutClass.of(600), LayoutClass.medium);
    expect(LayoutClass.of(839), LayoutClass.medium);
    expect(LayoutClass.of(840), LayoutClass.expanded);
  });

  testWidgets('a phone upright has a bottom bar and no rail, and search one tap away', (tester) async {
    await showAt(tester, const Size(390, 844));
    expect(find.byKey(ShellKeys.bar), findsOneWidget);
    expect(find.byKey(ShellKeys.rail), findsNothing);
    expect(find.byKey(const ValueKey('search')), findsOneWidget);
    final bar = tester.getRect(find.byKey(ShellKeys.bar));
    expect(bar.bottom, 844, reason: 'at the foot of the window');
  });

  testWidgets('a tablet has a rail with its labels, not extended', (tester) async {
    await showAt(tester, const Size(800, 1280));
    expect(find.byKey(ShellKeys.bar), findsNothing);
    expect(rail(tester).extended, isFalse);
    expect(rail(tester).labelType, NavigationRailLabelType.all);
    expect(find.byKey(const ValueKey('search')), findsOneWidget);
  });

  testWidgets('a desktop has the rail extended', (tester) async {
    await showAt(tester, const Size(1440, 900));
    expect(find.byKey(ShellKeys.bar), findsNothing);
    expect(rail(tester).extended, isTrue);
    expect(find.byKey(const ValueKey('search')), findsOneWidget);
  });

  testWidgets('the rail collapses to icons by its button and back, and the choice is kept', (tester) async {
    tester.view.physicalSize = const Size(1440, 900);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final layout = MemoryLayoutStore();
    Future<void> show() async {
      await tester.pumpWidget(
        MaterialApp(
          home: CatalogHome(key: UniqueKey(), api: FakeApi(), layout: layout, registry: TargetRegistry.standard()),
        ),
      );
      await tester.pumpAndSettle();
    }

    await show();
    expect(rail(tester).extended, isTrue);
    await tester.tap(find.byKey(ShellKeys.railToggle));
    await tester.pumpAndSettle();
    expect(rail(tester).extended, isFalse, reason: 'icons only');
    await show();
    expect(rail(tester).extended, isFalse, reason: 'the choice kept');
    await tester.tap(find.byKey(ShellKeys.railToggle));
    await tester.pumpAndSettle();
    expect(rail(tester).extended, isTrue);
  });

  testWidgets('search opens from the frame', (tester) async {
    await showAt(tester, const Size(390, 844));
    await tester.tap(find.byKey(const ValueKey('search')));
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('search-field')), findsOneWidget);
    await tester.enterText(find.byKey(const ValueKey('search-field')), 'north');
    await tester.pump(const Duration(milliseconds: 400));
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('card:a')), findsOneWidget);
  });

  testWidgets('sections the bottom bar has no room for are under more', (tester) async {
    tester.view.physicalSize = const Size(390, 844);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    await tester.pumpWidget(
      MaterialApp(
        home: ScaffoldShell(
          title: strings.appName,
          sections: [
            for (var i = 0; i < 7; i++)
              ShellSection(id: '$i', title: 'S$i', icon: Icons.circle, builder: (_) => Text('body $i')),
          ],
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect(find.text('S3'), findsOneWidget);
    expect(find.text('S4'), findsNothing);
    await tester.tap(find.byKey(ShellKeys.more));
    await tester.pumpAndSettle();
    await tester.tap(find.text('S6'));
    await tester.pumpAndSettle();
    expect(find.text('body 6'), findsOneWidget);
  });
}
