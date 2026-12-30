import 'package:areyto_app/api/api.dart';
import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/strings.dart';
import 'package:areyto_app/targets/registry.dart';
import 'package:areyto_app/targets/system.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'playback_test.dart' show Browser, open, picture, sound;
import 'support/app.dart';
import 'support/fake_api.dart';

const Shape film = Shape(temporality: 'recorded', structure: 'stream', stream: StreamShape(durationMs: 6000000));

const Playback both = Playback(choices: [sound, picture], height: 1080);

/// What the words on the button that plays the item say.
Finder playSays(String words) =>
    find.descendant(of: find.byKey(const ValueKey('item-play')), matching: find.text(words));

void main() {
  testWidgets('after playing, the item page shows the new place and Resume, and plays on from it', (tester) async {
    tester.view.physicalSize = const Size(390, 844);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final api = FakeApi(
      views: const ['card'],
      items: [fakeItem('v', 'broad', format: 'x/film', shape: film)],
    )..playbacks['v'] = both;
    final browser = Browser();
    await tester.pumpWidget(
      catalogApp(
        api: api,
        address: TestPageAddress('/all'),
        registry: TargetRegistry([SystemTarget(viewers: browser)]),
      ),
    );
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('card:v')));
    await tester.pumpAndSettle();
    expect(playSays(strings.play), findsOneWidget);

    Future<void> watch(Duration to) async {
      await tester.tap(find.byKey(const ValueKey('item-play')));
      await tester.pumpAndSettle();
      browser.made.last.onPosition!(to, true);
      await tester.tap(find.byTooltip(strings.back).last);
      await tester.pumpAndSettle();
    }

    await watch(const Duration(minutes: 30));
    expect(playSays(strings.resume), findsOneWidget);
    expect(tester.widget<LinearProgressIndicator>(find.byType(LinearProgressIndicator)).value, closeTo(0.3, 1e-9));

    await watch(const Duration(minutes: 40));
    expect(browser.made.last.start, const Duration(minutes: 30), reason: 'it went on from the new place');
    expect(tester.widget<LinearProgressIndicator>(find.byType(LinearProgressIndicator)).value, closeTo(0.4, 1e-9));

    await watch(const Duration(minutes: 99));
    expect(playSays(strings.play), findsOneWidget, reason: 'finished, so nothing to resume');
  });

  testWidgets('a film that stops for good says so, with Try again from where it was and the way back', (tester) async {
    final (browser, _) = await open(tester, both, at: 90000);
    browser.made.last.control!.report(position: const Duration(seconds: 90), playing: true);
    browser.made.last.onPosition!(const Duration(minutes: 20), true);
    await tester.pump(const Duration(seconds: 5));
    browser.made.last.onFailed!(strings.playFailed);
    await tester.pumpAndSettle();
    browser.made.last.onFailed!(strings.playFailed);
    await tester.pumpAndSettle();
    expect(find.text(strings.playFailed), findsOneWidget);
    expect(find.byTooltip(strings.back).hitTestable(), findsOneWidget);
    expect(find.byKey(const ValueKey('play-back')).hitTestable(), findsOneWidget, reason: 'the way back, in words');
    await tester.tap(find.byKey(const ValueKey('try-again')));
    await tester.pumpAndSettle();
    expect(browser.made.last.start, const Duration(minutes: 20));
    await tester.pump(const Duration(seconds: 40));
  });

  testWidgets('a film the node cannot be asked about says so in words, not the exception', (tester) async {
    final (browser, api) = await open(tester, both);
    browser.made.last.onPosition!(const Duration(minutes: 20), true);
    api.refuse = (call) => const ApiRefusal(0, 'ClientException: socket 10.0.0.9');
    browser.made.last.onFailed!(strings.playFailed);
    await tester.pumpAndSettle();
    browser.made.last.onFailed!(strings.playFailed);
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('try-again')));
    await tester.pumpAndSettle();
    expect(find.textContaining('ClientException'), findsNothing);
    expect(find.text(strings.nodeUnreachable), findsOneWidget);
    api.refuse = null;
    await tester.tap(find.byKey(const ValueKey('try-again')));
    await tester.pumpAndSettle();
    expect(browser.made.last.start, const Duration(minutes: 20));
    await tester.pump(const Duration(seconds: 40));
  });
}
