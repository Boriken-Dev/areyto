import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/layout_store.dart';
import 'package:areyto_app/sections/item.dart';
import 'package:areyto_app/sections/library.dart';
import 'package:areyto_app/shell/scaffold_shell.dart';
import 'package:areyto_app/views/card.dart';
import 'package:areyto_app/views/list.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/app.dart';
import 'support/fake_api.dart';

const Size compact = Size(390, 844);
const Size turned = Size(844, 390);
const Size medium = Size(700, 900);
const Size expanded = Size(1440, 900);

/// Every crossing of the width classes, both ways, from [compact], and a phone turned and turned back.
const List<Size> crossings = [medium, expanded, compact, expanded, medium, compact, turned, compact];

void resize(WidgetTester tester, Size size) {
  tester.view.physicalSize = size;
  tester.view.devicePixelRatio = 1;
}

/// The part of the window the items of [view] scroll in.
Rect areaOf(WidgetTester tester, Type view) =>
    tester.getRect(find.descendant(of: find.byType(view), matching: find.byType(Scrollable)).first);

/// The item at the top of [view]: of those more than half below its top edge, the highest, then the leftmost.
String topItem(WidgetTester tester, Type view, String prefix) {
  final area = areaOf(tester, view);
  final found = <(double, double, String)>[];
  final items = find.byWidgetPredicate(
    (w) => w.key is ValueKey<String> && (w.key! as ValueKey<String>).value.startsWith(prefix),
  );
  for (final element in items.evaluate()) {
    final box = element.renderObject! as RenderBox;
    final rect = box.localToGlobal(Offset.zero) & box.size;
    if (rect.center.dy > area.top) {
      found.add((rect.top, rect.left, (element.widget.key! as ValueKey<String>).value.substring(prefix.length)));
    }
  }
  found.sort((a, b) => a.$1 != b.$1 ? a.$1.compareTo(b.$1) : a.$2.compareTo(b.$2));
  return found.first.$3;
}

/// [ref] is in the first row of [view], at its top (the list's own padding allowed for).
void expectAtTop(WidgetTester tester, Type view, String prefix, String ref, {String? when}) {
  final item = find.byKey(ValueKey('$prefix$ref'));
  expect(item, findsOneWidget, reason: '$ref is built $when');
  final below = tester.getRect(item).top - areaOf(tester, view).top;
  expect(below, inInclusiveRange(-1, 60), reason: '$ref is at the top $when');
}

Future<void> scrollScreens(WidgetTester tester, Type view, {int screens = 3}) async {
  final area = areaOf(tester, view);
  for (var i = 0; i < screens * 2 + 1; i++) {
    await tester.drag(find.byType(view), Offset(0, -area.height / 2 - 20));
    await tester.pumpAndSettle();
  }
}

List<Item> many(int count, {String kind = 'tall'}) => [for (var i = 0; i < count; i++) fakeItem('i$i', kind)];

Future<FakeApi> showAll(WidgetTester tester, String view, {Size size = compact, List<Item>? items}) async {
  resize(tester, size);
  addTearDown(tester.view.reset);
  final api = FakeApi(views: const ['card', 'list'], items: items ?? many(400));
  await tester.pumpWidget(
    catalogApp(api: api, address: TestPageAddress('/all'), layout: MemoryLayoutStore({'view:all': view})),
  );
  await tester.pumpAndSettle();
  return api;
}

int firstPages(FakeApi api) => api.pages.where((p) => p.$2 == 0).length;

void main() {
  for (final (view, type, prefix) in const [('card', CardView, 'card:'), ('list', ItemListView, 'list-row:')]) {
    testWidgets('$view: every change of width keeps the section, asks nothing again and keeps the top item', (
      tester,
    ) async {
      final api = await showAll(tester, view);
      await scrollScreens(tester, type);
      final state = tester.state(find.byType(LibrarySection));
      final top = topItem(tester, type, prefix);
      expect(top, isNot('i0'));
      for (final size in crossings) {
        resize(tester, size);
        await tester.pumpAndSettle();
        expect(tester.state(find.byType(LibrarySection)), same(state), reason: 'the section at $size');
        expect(firstPages(api), 1, reason: 'no first page asked again at $size');
        expectAtTop(tester, type, prefix, top, when: 'at $size');
      }
    });

    testWidgets('$view: the filter panel and the rail folding keep the top item', (tester) async {
      final api = await showAll(tester, view, size: expanded);
      await scrollScreens(tester, type);
      final state = tester.state(find.byType(LibrarySection));
      final top = topItem(tester, type, prefix);
      for (final key in const [
        ValueKey('sort-filter'),
        ShellKeys.railToggle,
        ValueKey('sort-filter'),
        ShellKeys.railToggle,
      ]) {
        await tester.tap(find.byKey(key));
        await tester.pumpAndSettle();
        expect(tester.state(find.byType(LibrarySection)), same(state), reason: 'after $key');
        expectAtTop(tester, type, prefix, top, when: 'after $key');
      }
      expect(firstPages(api), 1);
    });
  }

  for (final (view, type, prefix) in const [('card', CardView, 'card:'), ('list', ItemListView, 'list-row:')]) {
    testWidgets('$view: larger text keeps the top item', (tester) async {
      addTearDown(tester.platformDispatcher.clearTextScaleFactorTestValue);
      // A wide window, where the header still fits text twice the size.
      await showAll(tester, view, size: expanded);
      await scrollScreens(tester, type);
      final top = topItem(tester, type, prefix);
      for (final scale in const [2.0, 1.0]) {
        tester.platformDispatcher.textScaleFactorTestValue = scale;
        await tester.pumpAndSettle();
        expectAtTop(tester, type, prefix, top, when: 'with text at $scale');
      }
    });
  }

  testWidgets('the cards of an item\'s parts keep the top one there when the window changes', (tester) async {
    resize(tester, compact);
    addTearDown(tester.view.reset);
    final whole = fakeItem(
      'show',
      'tall',
      shape: const Shape(temporality: 'static', structure: 'container'),
    );
    final api = FakeApi(items: [whole])..partLists['show'] = many(120);
    await tester.pumpWidget(catalogApp(api: api, address: TestPageAddress('/item/show')));
    await tester.pumpAndSettle();
    await scrollScreens(tester, ItemPage);
    final top = topItem(tester, ItemPage, 'card:');
    expect(top, isNot('i0'));
    for (final size in crossings) {
      resize(tester, size);
      await tester.pumpAndSettle();
      expectAtTop(tester, ItemPage, 'card:', top, when: 'at $size');
    }
  });

  testWidgets('a list left for an item keeps its place, also when the window changed meanwhile', (tester) async {
    await showAll(tester, 'card');
    await scrollScreens(tester, CardView);
    final top = topItem(tester, CardView, 'card:');
    double place() => tester.getRect(find.byKey(ValueKey('card:$top'))).top;
    final before = place();
    await tester.tap(find.byKey(ValueKey('card:$top')));
    await tester.pumpAndSettle();
    await tester.pageBack();
    await tester.pumpAndSettle();
    expect(place(), closeTo(before, 1), reason: 'back from the item');

    await tester.tap(find.byKey(ValueKey('card:$top')));
    await tester.pumpAndSettle();
    resize(tester, expanded);
    await tester.pumpAndSettle();
    await tester.pageBack();
    await tester.pumpAndSettle();
    expectAtTop(tester, CardView, 'card:', top, when: 'back to a wider window');
  });

  testWidgets('cards of several shapes: the top item stays in the top row, and scrolling goes both ways', (
    tester,
  ) async {
    final items = [
      for (var i = 0; i < 400; i++) fakeItem('i$i', const ['tall', 'broad', 'even'][i % 3]),
    ];
    await showAll(tester, 'card', items: items);
    await scrollScreens(tester, CardView);
    final top = topItem(tester, CardView, 'card:');
    resize(tester, expanded);
    await tester.pumpAndSettle();
    expectAtTop(tester, CardView, 'card:', top, when: 'wide');
    // What is above the top row is still there, down to the first item with its padding.
    for (var i = 0; i < 80 && find.byKey(const ValueKey('card:i0')).evaluate().isEmpty; i++) {
      await tester.drag(find.byType(CardView), const Offset(0, 600));
      await tester.pumpAndSettle();
    }
    await tester.drag(find.byType(CardView), const Offset(0, 2000));
    await tester.pumpAndSettle();
    expect(tester.getRect(find.byKey(const ValueKey('card:i0'))).top - areaOf(tester, CardView).top, closeTo(16, 1));
  });

  testWidgets('a window grown past the end of what is loaded asks for the next page', (tester) async {
    final api = await showAll(tester, 'list', size: const Size(390, 500));
    final list = find.descendant(of: find.byType(ItemListView), matching: find.byType(Scrollable)).first;
    final position = tester.state<ScrollableState>(list).position;
    for (var i = 0; i < 5; i++) {
      position.jumpTo(position.maxScrollExtent - 1800);
      await tester.pumpAndSettle();
    }
    expect(position.extentAfter, greaterThan(800));
    expect(api.pages.where((p) => p.$2 == 100), isEmpty);
    // The window now reaches past what is loaded, with nothing scrolled.
    resize(tester, const Size(390, 2400));
    await tester.pumpAndSettle();
    expect(tester.takeException(), isNull);
    expect(api.pages.where((p) => p.$2 == 100), hasLength(1));
  });

  testWidgets('near the end, a wider window shows the last items at its foot, with no blank under them', (
    tester,
  ) async {
    await showAll(tester, 'card', items: many(90));
    for (final size in const [medium, expanded]) {
      resize(tester, compact);
      await tester.pumpAndSettle();
      for (var i = 0; i < 40; i++) {
        await tester.drag(find.byType(CardView), const Offset(0, -600));
        await tester.pumpAndSettle();
      }
      expect(find.byKey(const ValueKey('card:i89')), findsOneWidget);
      resize(tester, size);
      await tester.pumpAndSettle();
      final foot = areaOf(tester, CardView).bottom - tester.getRect(find.byKey(const ValueKey('card:i89'))).bottom;
      expect(foot, inInclusiveRange(-1, 100), reason: 'the last row at the foot at $size');
      await tester.drag(find.byType(CardView), const Offset(0, -600));
      await tester.pumpAndSettle();
      final after = areaOf(tester, CardView).bottom - tester.getRect(find.byKey(const ValueKey('card:i89'))).bottom;
      expect(after, inInclusiveRange(-1, 100), reason: 'nothing to scroll to past the end at $size');
    }
  });
}
