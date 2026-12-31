import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/player/player_page.dart';
import 'package:areyto_app/sections/item.dart';
import 'package:caney/shell.dart' show SearchField;
import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/app.dart';
import 'support/fake_api.dart';

/// What the app put on the clipboard, the last last.
List<String> clipboard(WidgetTester tester) {
  final copied = <String>[];
  final messenger = tester.binding.defaultBinaryMessenger;
  messenger.setMockMethodCallHandler(SystemChannels.platform, (call) async {
    if (call.method == 'Clipboard.setData') copied.add((call.arguments as Map)['text'] as String);
    return null;
  });
  addTearDown(() => messenger.setMockMethodCallHandler(SystemChannels.platform, null));
  return copied;
}

/// Drags a mouse over the words [text] finds, from before the first to after the last, and asks for a copy.
Future<void> dragAndCopy(WidgetTester tester, Finder text) async {
  final box = tester.getRect(text);
  final mouse = await tester.startGesture(box.centerLeft + const Offset(1, 0), kind: PointerDeviceKind.mouse);
  await tester.pump();
  await mouse.moveTo(box.center);
  await tester.pump();
  await mouse.moveTo(box.centerRight - const Offset(1, 0));
  await tester.pump();
  await mouse.up();
  await tester.pumpAndSettle();
  await tester.sendKeyDownEvent(LogicalKeyboardKey.controlLeft);
  await tester.sendKeyEvent(LogicalKeyboardKey.keyC);
  await tester.sendKeyUpEvent(LogicalKeyboardKey.controlLeft);
  await tester.pumpAndSettle();
}

void main() {
  void wide(WidgetTester tester) {
    tester.view.physicalSize = const Size(1200, 800);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
  }

  FakeApi one() => FakeApi(
    items: [fakeItem('i0', 'even', title: 'North star')],
    values: {
      'i0': const [FacetValue(facet: 'summary', value: 'What it is about.', source: 'nfo')],
    },
  );

  testWidgets('the words of an item\'s page are copied', (tester) async {
    wide(tester);
    final copied = clipboard(tester);
    await tester.pumpWidget(catalogApp(api: one(), address: TestPageAddress('/item/i0')));
    await tester.pumpAndSettle();
    await dragAndCopy(tester, find.text('What it is about.'));
    expect(copied, hasLength(1));
    expect('What it is about.', contains(copied.single));
    expect(copied.single.length, greaterThan(10));
  });

  testWidgets('a drag over a card\'s words copies them and opens nothing; a click still opens it', (tester) async {
    wide(tester);
    final copied = clipboard(tester);
    await tester.pumpWidget(catalogApp(api: one(), address: TestPageAddress('/all')));
    await tester.pumpAndSettle();
    final card = find.byKey(const ValueKey('card:i0'));
    await dragAndCopy(tester, find.descendant(of: card, matching: find.text('North star')));
    expect(find.byType(ItemPage), findsNothing);
    expect(copied, hasLength(1));
    expect('North star', contains(copied.single));
    expect(copied.single.length, greaterThan(4));

    await tester.tap(card, kind: PointerDeviceKind.mouse);
    await tester.pumpAndSettle();
    expect(find.byType(ItemPage), findsOneWidget);
  });

  testWidgets('the player\'s words are left to its own presses', (tester) async {
    wide(tester);
    await tester.pumpWidget(catalogApp(api: one(), address: TestPageAddress('/item/i0/play')));
    await tester.pumpAndSettle();
    expect(find.descendant(of: find.byType(PlayerPage), matching: find.byType(SelectableRegion)), findsNothing);
    expect(find.ancestor(of: find.byType(PlayerPage), matching: find.byType(SelectableRegion)), findsNothing);
  });

  testWidgets('up and down arrows move the caret in a text field on a page whose text is selectable', (tester) async {
    wide(tester);
    await tester.pumpWidget(catalogApp(api: one(), address: TestPageAddress('/search')));
    await tester.pumpAndSettle();
    final field = find.byKey(const ValueKey('search-field'));
    await tester.enterText(field, 'north star');
    await tester.pump(const Duration(milliseconds: 350));
    await tester.pumpAndSettle();
    final controller = tester.widget<SearchField>(field).controller!;
    controller.selection = const TextSelection.collapsed(offset: 5);
    await tester.pump();
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowDown);
    await tester.pump();
    expect(controller.selection.extentOffset, 10);
    await tester.sendKeyEvent(LogicalKeyboardKey.arrowUp);
    await tester.pump();
    expect(controller.selection.extentOffset, 0);
  });
}
