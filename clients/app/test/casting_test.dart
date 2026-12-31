import 'dart:async';

import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/layout_store.dart';
import 'package:areyto_app/players/node_device.dart';
import 'package:areyto_app/strings.dart';
import 'package:areyto_app/targets/registry.dart';
import 'package:areyto_app/targets/system.dart';
import 'package:caney_player/caney_player.dart' show PlayerPhase, PlayerState, PlayerStretch;
import 'package:caney_player/elsewhere_widgets.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/app.dart';
import 'support/devices.dart';
import 'support/fake_api.dart';
import 'support/player.dart';

const choice = PlaybackChoice(
  how: 'original',
  format: 'video/x-film',
  url: 'http://node.invalid/api/v1/items/v/stream',
);
const minute = Duration(minutes: 1);

final film = fakeItem(
  'v',
  'broad',
  title: 'The Film',
  format: 'video/x-film',
  shape: const Shape(temporality: 'recorded', structure: 'stream', stream: StreamShape(durationMs: 6000000)),
);

DeviceApi node({List<Offer>? offers}) =>
    DeviceApi(items: [film], offers: offers ?? [castOffer(living), castOffer(kitchen)]);

/// Time for the node to be asked and the device to answer.
Future<void> pass(WidgetTester tester, [int seconds = 3]) async {
  for (var i = 0; i < seconds * 4; i++) {
    await tester.pump(const Duration(milliseconds: 250));
  }
}

/// The app signed in to [api], at [address].
Future<Players> app(WidgetTester tester, DeviceApi api, {String address = '/item/v/play'}) async {
  tester.view.physicalSize = const Size(390, 844);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  final players = standInPlayers();
  await tester.pumpWidget(
    catalogApp(
      api: api,
      address: TestPageAddress(address),
      registry: TargetRegistry([SystemTarget(links: MemoryLayoutStore())]),
    ),
  );
  await pass(tester);
  return players;
}

/// The player page with the film playing here at ten minutes.
Future<Players> playing(WidgetTester tester, DeviceApi api) async {
  final players = await app(tester, api);
  players.last
    ..shows(choice)
    ..at(minute * 10);
  await pass(tester, 1);
  return players;
}

Future<void> openList(WidgetTester tester) async {
  await tester.tap(find.byType(ElsewhereButton<String>));
  await pass(tester, 1);
}

/// Sends what the page shows to the device called [name]; the player here then has nothing, as a closed one does.
Future<void> send(WidgetTester tester, Players players, String name) async {
  await openList(tester);
  await tester.tap(find.text(name));
  await pass(tester);
  players.last.show(const PlayerState());
  await pass(tester, 1);
}

void main() {
  testWidgets('the button lists the devices of the item\'s cast offers, asked again as the list opens', (tester) async {
    final api = node();
    await playing(tester, api);
    expect(find.byType(ActionChip), findsNothing, reason: 'a device is not a chip over the player');
    final asked = api.asked.where((a) => a == 'targets v').length;

    await openList(tester);

    expect(find.text('Living room'), findsOneWidget);
    expect(find.text('Kitchen'), findsOneWidget);
    expect(find.textContaining('Speaker'), findsOneWidget);
    expect(api.asked.where((a) => a == 'targets v'), hasLength(asked + 1));
  });

  testWidgets('an item with no cast target has no button', (tester) async {
    await playing(tester, node(offers: const []));
    expect(find.byType(ElsewhereButton<String>), findsNothing);
  });

  testWidgets('what plays here goes on from its place on a device, stands as sent, and stops here', (tester) async {
    final api = node();
    final players = await playing(tester, api);

    await send(tester, players, 'Living room');

    expect(api.plays, [('v', 'living', minute * 10, true)]);
    expect(api.asked, contains('command s1 play'));
    expect(players.last.told, contains('close'));
    expect(find.text('Playing on Living room'), findsOneWidget);
    final written = api.places.length;
    expect(api.places.last.$2, 600000, reason: 'written as it left');
    await pass(tester, 40);
    expect(api.places, hasLength(written), reason: 'the node keeps the place from here on');
  });

  testWidgets('pause and seek drive the device, and stopping there brings the picture back where it was', (
    tester,
  ) async {
    final api = node();
    final players = await playing(tester, api);
    await send(tester, players, 'Living room');

    await tester.tap(find.byKey(const ValueKey('player-play')));
    await pass(tester);
    expect(api.asked, contains('command s1 pause'));
    expect(find.text('Paused on Living room'), findsOneWidget);
    await tester.tap(find.byTooltip(strings.forward30()));
    await pass(tester);
    expect(api.asked, contains(startsWith('command s1 seek 63')));
    final there = api.held['s1']!.positionMs;
    final here = players.last.told.length;

    await tester.tap(find.text('Stop there'));
    await pass(tester);

    expect(api.asked, contains('stop s1'));
    expect(api.held, isEmpty);
    expect(players.last.told.skip(here).where((t) => t.startsWith('open')), [
      'open original start ${Duration(milliseconds: there)} paused begin at 3000000',
    ]);
  });

  testWidgets('playing here again takes it from where the device has it', (tester) async {
    final api = node();
    final players = await playing(tester, api);
    await send(tester, players, 'Living room');
    api.held['s1']!
      ..positionMs = 900000
      ..state = 'paused';
    await pass(tester);
    final here = players.last.told.length;

    await tester.tap(find.text('Play here'));
    await pass(tester);
    players.last.shows(choice, phase: PlayerPhase.paused);
    await pass(tester);

    final told = players.last.told.skip(here).toList();
    expect(told.first, 'open original start 0:15:00.000000 paused begin at 3000000');
    expect(api.asked, contains('stop s1'));
    expect(find.text('Paused on Living room'), findsNothing);
  });

  testWidgets('a film on a device is in a bar elsewhere, which opens its page, and it is not opened here as well', (
    tester,
  ) async {
    final api = node();
    final players = await playing(tester, api);
    await send(tester, players, 'Living room');

    await tester.tap(find.byTooltip(strings.back));
    await pass(tester);
    expect(find.byType(ElsewhereBar<String>), findsOneWidget, reason: 'on the item\'s page');
    await tester.tap(find.byTooltip(strings.back));
    await pass(tester);
    expect(find.byType(ElsewhereBar<String>), findsOneWidget, reason: 'and on the home, above the bottom bar');
    expect(find.text('The Film'), findsWidgets);
    final asked = api.asked.where((a) => a == 'playback v').length;

    await tester.tap(find.text('Playing on Living room'));
    await pass(tester);

    expect(find.text('Stop there'), findsOneWidget, reason: 'its player page');
    expect(api.asked.where((a) => a == 'playback v'), hasLength(asked));
  });

  testWidgets('a device that cannot take the item says why, and it goes on here', (tester) async {
    final api = node()..refusing = 'this device cannot take it';
    final players = await playing(tester, api);

    await openList(tester);
    await tester.tap(find.text('Living room'));
    await pass(tester);

    expect(find.text('It could not be moved: this device cannot take it'), findsOneWidget);
    expect(players.last.told, isNot(contains('close')));
  });

  testWidgets('while it is being sent it can be called off, and what the node then makes is ended', (tester) async {
    final api = node()..sending = Completer<void>();
    final players = await playing(tester, api);

    await openList(tester);
    await tester.tap(find.text('Living room'));
    await pass(tester, 1);
    expect(find.textContaining('Starting on Living room'), findsOneWidget);
    // Over the picture, clear of the bar at the top.
    final cancel = find.text('Cancel the move');
    expect(tester.getTopLeft(cancel).dy, greaterThan(tester.getBottomLeft(find.byType(ElsewhereButton<String>)).dy));
    await tester.tap(cancel);
    await pass(tester);
    api.sending!.complete();
    await pass(tester);

    expect(api.asked, contains('stop s1'));
    expect(api.held, isEmpty);
    expect(players.last.told, isNot(contains('close')));
  });

  testWidgets('a node that stops answering says so, and a session it lists no longer is gone', (tester) async {
    final api = node();
    final players = await playing(tester, api);
    await send(tester, players, 'Living room');

    api.unreachable = true;
    await pass(tester);
    expect(find.text('Living room is not answering. Trying again…'), findsOneWidget);
    api
      ..unreachable = false
      ..held.clear();
    await pass(tester);

    expect(find.text('Living room is no longer connected'), findsOneWidget);
  });

  testWidgets('a device the node cannot reach is said to be away, and is back when it answers', (tester) async {
    final api = node();
    final players = await playing(tester, api);
    await send(tester, players, 'Living room');

    api.held['s1']!.away = true;
    await pass(tester);
    expect(find.text('Living room is not answering. Trying again…'), findsOneWidget);
    api.held['s1']!.away = false;
    await pass(tester);

    expect(find.text('Playing on Living room'), findsOneWidget);
  });

  test('a live item on a device keeps its stretch and how far behind it is', () async {
    final device = NodeDevice(
      api: node(),
      target: 'cast',
      destination: 'living',
      ask: () {},
      released: (_) {},
      held: const TargetSession(session: 's1', item: 'v', target: 'cast', destination: living, yours: true),
    );
    addTearDown(device.player.dispose);
    device.read(
      TargetSession(
        session: 's1',
        item: 'v',
        target: 'cast',
        destination: living,
        yours: true,
        state: TargetState.of(const {
          'state': 'playing',
          'position_ms': 7190000,
          'live': true,
          'live_moves': false,
          'behind_ms': 10000,
          'seekable': {'axis': 'time', 'start': 3600000, 'end': 7200000},
        }),
      ),
    );
    await Future<void>.delayed(Duration.zero);

    final shown = device.player.reported.value;
    expect(shown.isLive, isTrue);
    expect(shown.liveRange, const PlayerStretch(Duration(hours: 1), Duration(hours: 2)));
    expect(shown.liveMoves, isFalse);
    expect(shown.behind, const Duration(seconds: 10));
  });

  testWidgets('signing in takes up what the person still has on a device, and signing out stops it', (tester) async {
    final api = node()
      ..held['s6'] = Held('v', kitchen, state: 'playing', yours: false)
      ..held['s7'] = Held('v', living, positionMs: 1200000);

    await app(tester, api, address: '/');

    expect(find.text('Paused on Living room'), findsOneWidget);
    expect(find.text('The Film'), findsWidgets);
    expect(api.plays, isEmpty);
    expect(api.asked.where((a) => a.startsWith('command') || a.startsWith('stop')), isEmpty);

    await fromAccountMenu(tester, 'sign-out');
    await pass(tester);

    expect(api.asked.where((a) => a.startsWith('stop') || a.startsWith('sign-out')), ['stop s7', 'sign-out']);
    expect(find.byType(ElsewhereBar<String>), findsNothing);
  });
}
