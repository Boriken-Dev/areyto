import 'package:areyto_app/api/api.dart';
import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/layout_store.dart';
import 'package:areyto_app/player/player_page.dart';
import 'package:areyto_app/strings.dart';
import 'package:areyto_app/targets/registry.dart';
import 'package:areyto_app/targets/system.dart';
import 'package:areyto_app/theme.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/app.dart';
import 'support/fake_api.dart';
import 'support/player.dart';

/// The one record a node keeps for the account, whatever it is signed in from.
class Record {
  Map<Object?, Object?> held = {'another': 'kept'};

  Future<Object?> routes(String method, String path, Object? body) async {
    if (path != '/api/v1/account/settings') throw ApiRefusal(404, 'no such route: $path', code: 'not_found');
    if (method != 'PUT') return held;
    held = body! as Map<Object?, Object?>;
    return null;
  }
}

/// Waits for what is being read, the settings part and its forms among it.
Future<void> settle(WidgetTester tester) async {
  for (var i = 0; i < 3; i++) {
    await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 20)));
    await tester.pumpAndSettle();
  }
}

Future<void> chooseIn(WidgetTester tester, String path, String choice) async {
  await tester.tap(find.byKey(Key('form-field-$path')));
  await settle(tester);
  await tester.ensureVisible(find.text(choice).last);
  await tester.pumpAndSettle();
  await tester.tap(find.text(choice).last);
  await settle(tester);
}

void main() {
  testWidgets('a language preferred here is what an item starts with, after signing in again elsewhere too', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(1400, 2400);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final record = Record();
    await tester.pumpWidget(
      catalogApp(api: FakeApi()..routes = record.routes, address: TestPageAddress('/settings/playback')),
    );
    await settle(tester);
    await chooseIn(tester, 'sound.language', 'French');
    await chooseIn(tester, 'subtitles.show', 'Always');
    await tester.tap(find.widgetWithText(FilledButton, strings.save));
    await settle(tester);
    expect(record.held['sound'], {'language': 'fr'});
    expect(record.held['subtitles'], containsPair('show', 'always'));
    expect(record.held['another'], 'kept', reason: 'what the page does not name stays');
    await tester.pumpWidget(const SizedBox());

    final item = fakeItem(
      'v',
      'broad',
      format: 'video/x-film',
      shape: const Shape(temporality: 'recorded', structure: 'stream', stream: StreamShape(durationMs: 6000000)),
    );
    final elsewhere = FakeApi(items: [item])
      ..routes = record.routes
      ..playbacks['v'] = const Playback(
        choices: [PlaybackChoice(how: 'original', format: 'x/film', url: 'http://node.invalid/film', takes: true)],
        sounds: [
          MediaTrack(kind: MediaTrack.sound, language: 'en', isDefault: true),
          MediaTrack(kind: MediaTrack.sound, language: 'fre'),
        ],
      );
    await tester.pumpWidget(
      catalogApp(key: UniqueKey(), api: elsewhere, address: TestPageAddress('/settings/playback')),
    );
    await settle(tester);
    expect(find.text('French'), findsOneWidget);
    expect(find.text('Always'), findsOneWidget);
    await tester.pumpWidget(const SizedBox());

    standInPlayers();
    await tester.pumpWidget(
      MaterialApp(
        theme: mediaTheme(),
        home: PlayerPage(
          item: item,
          api: elsewhere,
          registry: TargetRegistry([SystemTarget(links: MemoryLayoutStore())]),
        ),
      ),
    );
    await tester.pumpAndSettle();
    expect([for (final ask in elsewhere.playbackAsks) ask.sound], [null, 1]);
    await tester.pump(const Duration(seconds: 40));
  });
}
