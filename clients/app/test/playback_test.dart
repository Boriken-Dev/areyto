import 'package:areyto_app/api/api.dart';
import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/layout_store.dart';
import 'package:areyto_app/player/player_page.dart';
import 'package:areyto_app/strings.dart';
import 'package:areyto_app/targets/registry.dart';
import 'package:areyto_app/targets/system.dart';
import 'package:areyto_app/targets/takes.dart';
import 'package:areyto_app/theme.dart';
import 'package:caney/playback.dart';
import 'package:caney_player/caney_player.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/fake_api.dart';
import 'support/player.dart';

const list = 'application/vnd.apple.mpegurl';
const node = 'http://node.invalid';
const original = PlaybackChoice(how: 'original', format: 'x/film; codecs="a,z"', url: '$node/original');
const sound = PlaybackChoice(
  how: 'sound',
  format: '$list; codecs="a,b"',
  url: '$node/sound',
  takes: true,
  changes: ['sound converted from Z to B', 'sound mixed from 5.1 to stereo'],
);
const picture = PlaybackChoice(
  how: 'picture',
  format: '$list; codecs="a,b"',
  url: '$node/picture',
  takes: true,
  changes: ['picture converted from A to C'],
);
const small = PlaySize(name: 'Small', height: 480, rateKbps: 1500);
const medium = PlaySize(name: 'Medium', height: 720, rateKbps: 3000);
const own = PlaySize(height: 1080, rateKbps: 30000);
const several = PlaybackChoice(
  how: 'several',
  format: '$list; codecs="a,b"',
  url: '$node/several',
  takes: true,
  sizes: [small, medium, own],
);

/// The sizes of [several] as a player holds them.
const levels = [
  PlayerSize(id: '0', width: 854, height: 480, bitsPerSecond: 1500000),
  PlayerSize(id: '1', width: 1280, height: 720, bitsPerSecond: 3000000),
  PlayerSize(id: '2', width: 1920, height: 1080, bitsPerSecond: 30000000),
];
const tracks = [
  MediaTrack(kind: MediaTrack.sound, codec: 'z', language: 'es', channels: 6, isDefault: true),
  MediaTrack(kind: MediaTrack.sound, codec: 'z', name: 'Remarks', channels: 2),
];

/// The player page open on an item the node answers [answer] of, on a device that says [plays].
Future<(Players, FakeApi)> open(
  WidgetTester tester,
  Playback answer, {
  Plays Function(Packaging, String?)? plays,
  int? at,
  LayoutStore? links,
  String format = 'video/x-film',
  Map<String, Object?>? record,
  List<Chapter> chapters = const [],
}) async {
  tester.view.physicalSize = const Size(390, 844);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  final players = standInPlayers(plays: plays);
  final item = fakeItem(
    'v',
    'broad',
    format: format,
    shape: const Shape(temporality: 'recorded', structure: 'stream', stream: StreamShape(durationMs: 6000000)),
    state: at == null ? null : UserState(positionMs: at),
  );
  final api = FakeApi(items: [item])..playbacks['v'] = answer;
  if (at != null) api.states['v'] = item.state!;
  if (record != null) api.routes = (_, _, _) async => record;
  await tester.pumpWidget(
    MaterialApp(
      theme: mediaTheme(),
      home: PlayerPage(
        item: item,
        api: api,
        chapters: chapters,
        registry: TargetRegistry([SystemTarget(links: links ?? MemoryLayoutStore())]),
      ),
    ),
  );
  await tester.pumpAndSettle();
  return (players, api);
}

Future<void> pick(WidgetTester tester, String row) async {
  await tester.tap(find.byKey(const ValueKey('player-options')));
  await tester.pumpAndSettle();
  await tester.ensureVisible(find.byKey(ValueKey(row)));
  await tester.pumpAndSettle();
  await tester.tap(find.byKey(ValueKey(row)));
  await tester.pumpAndSettle();
}

List<int?> written(FakeApi api) => [for (final (_, ms, _, _) in api.places) ms];

void main() {
  const both = Playback(choices: [original, sound, picture], sounds: tracks, height: 1080);

  test('the node is told each codec a device says yes to, and a playlist only where one is played', () async {
    final lists = <String>{};
    Future<Plays> plays(Packaging packaging, String? format) async {
      if (packaging == Packaging.hls) lists.add(format!);
      return format == 'audio/mpeg' ||
              (format!.startsWith('video/mp4;') &&
                  (format.contains('avc1.64') || format.contains('"mp4a.40.2"') || format.contains('hvc1.1.')))
          ? Plays.yes
          : Plays.no;
    }

    expect(await takesOf(plays, playlists: false), ['video/mp4; codecs="avc1.640034,mp4a.40.2"', 'audio/mpeg']);
    expect(lists, isEmpty);
    expect(
      (await takesOf(plays, playlists: true)).last,
      '$list; codecs="avc1.640034,mp4a.40.2"',
      reason: 'and a codec played in some of its forms only is not said',
    );
    expect(lists, contains('video/mp4; codecs="vp8"'), reason: 'a playlist is asked about as its segments');
    expect(await takesOf((_, format) async => format == 'audio/wav' ? Plays.unknown : Plays.no, playlists: true), [
      'audio/wav',
    ], reason: 'a maybe is a yes');
    expect(isPlaylist('$list; codecs="a"'), isTrue);
    expect(isPlaylist('video/mp4'), isFalse);
  });

  test('a playlist is opened as one, asked for as its segments, and a converted way is given a minute to show', () {
    final converted = wayFor(sound);
    expect(converted.packaging, Packaging.hls);
    expect(converted.codecs, 'video/mp4; codecs="a,b"');
    expect(converted.patience, const Duration(seconds: 60));
    expect(converted.address, Uri.parse('$node/sound'));
    final asItIs = wayFor(original);
    expect(asItIs.packaging, Packaging.file);
    expect(asItIs.codecs, original.format);
    expect(asItIs.patience, const Duration(seconds: 60));
    expect(wayFor(original, asSaid: false).codecs, isNull, reason: 'tried whatever the device says of it');
    expect(wayFor(const PlaybackChoice(how: 'bare', format: list, url: '$node/bare')).codecs, isNull);
  });

  testWidgets('the choices taken are the ways, from the person\'s place, and the note follows the way that plays', (
    tester,
  ) async {
    final (players, api) = await open(tester, both, at: 90000);
    final player = players.last;
    expect(player.told, ['open sound picture start 0:01:30.000000 begin at 3000000']);
    expect(api.playbackAsks.single.takes, contains(startsWith('$list; codecs=')));

    player.shows(sound);
    await tester.pumpAndSettle();
    expect(
      find.text(
        'Sound converted from Z to B, sound mixed from 5.1 to stereo, as this browser does not play it as it is',
      ),
      findsOneWidget,
    );
    player.shows(picture);
    await tester.pumpAndSettle();
    expect(find.textContaining('icture converted from A to C'), findsOneWidget);
    expect(find.textContaining('ound converted'), findsNothing);
    expect(find.byType(PictureSurface), findsOneWidget);
    await tester.pump(const Duration(seconds: 40));
  });

  testWidgets('a place is kept as it plays, when paused, when the page is hidden, at the end and when it goes', (
    tester,
  ) async {
    final (players, api) = await open(tester, both, at: 90000);
    final player = players.last..shows(sound);
    player.at(const Duration(minutes: 10));
    await tester.pump(const Duration(seconds: 3));
    expect(written(api), [600000], reason: 'as it plays');

    player.at(const Duration(minutes: 11));
    player.shows(sound, phase: PlayerPhase.paused);
    await tester.pump();
    expect(written(api), [600000, 660000], reason: 'at once on a pause');

    player.shows(sound);
    player.at(const Duration(minutes: 12));
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.hidden);
    await tester.pump();
    expect(written(api), [600000, 660000, 720000], reason: 'the page was hidden');
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.inactive);
    tester.binding.handleAppLifecycleStateChanged(AppLifecycleState.resumed);

    player.at(const Duration(minutes: 13));
    await tester.pumpWidget(const SizedBox());
    await tester.pump();
    expect(written(api), [600000, 660000, 720000, 780000], reason: 'the page went');
    expect(player.told, contains('dispose'));
  });

  testWidgets('the end of a stream of unknown length is its length', (tester) async {
    final (players, api) = await open(tester, both);
    final player = players.last..shows(sound, length: null);
    player.at(const Duration(minutes: 20));
    player.shows(sound, length: null, phase: PlayerPhase.ended);
    await tester.pump();
    expect(api.places.last.$4, isTrue, reason: 'it counts as played');
  });

  testWidgets('one that cannot be played says why, with Try again, which asks anew from the place, and Back', (
    tester,
  ) async {
    final (players, api) = await open(tester, both);
    final player = players.last..shows(sound);
    player.at(const Duration(seconds: 50));
    await tester.pumpAndSettle();
    player.fails(PlayerFailure(way: wayFor(picture), problem: PlayerProblem.broken));
    await tester.pumpAndSettle();
    expect(find.text(strings.playFailed), findsOneWidget);
    expect(find.byType(PictureSurface), findsNothing);
    expect(find.byKey(const ValueKey('play-back')).hitTestable(), findsOneWidget);
    expect(find.byTooltip(strings.back).hitTestable(), findsOneWidget);
    expect(player.told, isNot(contains('close')), reason: 'it has stopped by itself');

    await tester.tap(find.text(strings.retry));
    await tester.pumpAndSettle();
    expect(api.playbackAsks, hasLength(2));
    expect(player.told.last, 'open sound picture start 0:00:50.000000 begin at 3000000');
    expect(players.made, hasLength(1));

    player.fails(PlayerFailure(way: wayFor(sound), problem: PlayerProblem.scriptNotLoaded));
    await tester.pumpAndSettle();
    expect(find.text(strings.noPlaylistPlayer), findsOneWidget);
    await tester.pump(const Duration(seconds: 40));
  });

  testWidgets('a node that refuses a new ask stops what plays and says so', (tester) async {
    final (players, api) = await open(tester, both);
    final player = players.last..shows(sound);
    await tester.pumpAndSettle();
    api.refuse = (call) => call.startsWith('playback') ? const ApiRefusal(503, 'no converter is free') : null;
    await pick(tester, 'play-sound:1');
    expect(player.told.last, 'close');
    expect(find.byKey(const ValueKey('play-failed')), findsOneWidget);
    await tester.pump(const Duration(seconds: 40));
  });

  testWidgets('as it is, another sound track and a smaller picture are in the menu, and keep the place', (
    tester,
  ) async {
    final (players, api) = await open(tester, both);
    final player = players.last..shows(sound);
    player.at(const Duration(seconds: 70));
    await tester.pumpAndSettle();
    await pick(tester, 'play-original');
    expect(player.told.last, 'open original start 0:01:10.000000 begin at 3000000');
    player.shows(original);
    await tester.pumpAndSettle();
    expect(find.byKey(const ValueKey('player-note')), findsNothing, reason: 'nothing is converted');

    await pick(tester, 'play-sound:1');
    expect(api.playbackAsks.last.sound, 1);
    expect(player.told.last, 'open sound picture start 0:01:10.000000 begin at 3000000');
    await pick(tester, 'play-height:480');
    expect(api.playbackAsks.last.maxHeight, 480);
    expect(api.playbackAsks.last.sound, 1, reason: 'the track picked stays');
    expect(player.told.last, 'open sound picture start 0:01:10.000000 begin at 3000000');
    expect(find.textContaining('as you asked'), findsOneWidget);

    await tester.tap(find.byKey(const ValueKey('player-options')));
    await tester.pumpAndSettle();
    expect(find.text('Spanish · Z · 5.1'), findsOneWidget);
    expect(find.text('Remarks · Z · Stereo'), findsOneWidget);
    expect(find.text('1080p'), findsNothing, reason: 'only what is smaller than it is');
    await tester.tap(find.byKey(const ValueKey('play-height:480')));
    await tester.pumpAndSettle();
    expect(players.made, hasLength(1), reason: 'one player all along');
    await tester.pump(const Duration(seconds: 40));
  });

  testWidgets('a player that moves between sizes says which plays, and holds one without starting again', (
    tester,
  ) async {
    final (players, api) = await open(
      tester,
      const Playback(choices: [original, several], sounds: tracks, height: 1080),
    );
    final player = players.last;
    expect(player.told, ['open several begin at 3000000']);
    player.shows(several, sizes: levels, size: levels[1]);
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('player-options')));
    await tester.pumpAndSettle();
    expect(find.text(strings.playingNow('Medium')), findsOneWidget);
    expect(find.text('1080p'), findsOneWidget, reason: 'its own size is called by its lines');
    player.shows(several, sizes: levels, size: levels[0]);
    await tester.pumpAndSettle();
    expect(find.text(strings.playingNow('Small')), findsOneWidget, reason: 'the open menu follows');
    await tester.tap(find.byKey(const ValueKey('play-size:720:3000')));
    await tester.pumpAndSettle();
    expect(player.told.last, 'hold 1');

    await tester.tap(find.byKey(const ValueKey('player-options')));
    await tester.pumpAndSettle();
    expect(find.textContaining('Now '), findsNothing, reason: 'a size held is the one picked');
    await tester.tap(find.byKey(const ValueKey('play-automatic')));
    await tester.pumpAndSettle();
    expect(player.told.last, 'hold null');
    expect(player.told.where((ask) => ask.startsWith('open')), hasLength(1), reason: 'the same way all along');
    expect(api.playbackAsks, hasLength(1));

    // Another sound is another stream, of the size held.
    await pick(tester, 'play-size:480:1500');
    expect(player.told.last, 'hold 0');
    await pick(tester, 'play-sound:1');
    expect(api.playbackAsks.last.maxHeight, 480);
    expect(api.playbackAsks.last.maxRateKbps, 1500);
    expect(api.playbackAsks.last.sound, 1);
    expect(player.told.last, 'open several begin at 3000000');
    await tester.pump(const Duration(seconds: 40));
  });

  testWidgets('what the link carried is kept over visits and given to the next open', (tester) async {
    final links = MemoryLayoutStore();
    final (players, _) = await open(tester, both, links: links);
    final player = players.last
      ..linkOf(wayFor(sound).address, PlayerLink(lag: null, bitsPerSecond: 12345678, measured: DateTime(2026)))
      ..shows(sound);
    player.at(const Duration(seconds: 1));
    await tester.pumpAndSettle();
    expect(links.read(linkKey), '12345');

    await tester.pumpWidget(const SizedBox());
    final (again, _) = await open(tester, both, links: links);
    expect(again.last.told.first, 'open sound picture link 12345000');
    await tester.pump(const Duration(seconds: 40));
  });

  testWidgets('an item played as it is gives way to its sizes unless the link carries it', (tester) async {
    const plain = PlaybackChoice(
      how: 'original',
      format: 'x/film; codecs="a,b"',
      url: '$node/original',
      takes: true,
      rateKbps: 30000,
    );
    const answer = Playback(choices: [plain, several], height: 1080);
    expect((await open(tester, answer)).$1.last.told.first, 'open several original begin at 3000000');
    await tester.pumpWidget(const SizedBox());
    final fast = MemoryLayoutStore({linkKey: '80000'});
    expect((await open(tester, answer, links: fast)).$1.last.told.first, 'open original several link 80000000');
    await tester.pumpWidget(const SizedBox());
    const alone = Playback(choices: [plain, sound], height: 1080);
    expect(
      (await open(tester, alone)).$1.last.told.first,
      'open original sound begin at 3000000',
      reason: 'without sizes the order is the node\'s',
    );
    await tester.pump(const Duration(seconds: 40));
  });

  testWidgets('a sound alone is opened with no picture', (tester) async {
    final (players, _) = await open(tester, both, format: 'audio/x-any');
    expect(players.last.told, ['open sound picture no picture begin at 3000000']);
    await tester.pump(const Duration(seconds: 40));
  });

  testWidgets('a sound a browser withholds waits for a press, which gets it back and plays', (tester) async {
    final (players, _) = await open(tester, both);
    final player = players.last..shows(sound, silenced: true);
    await tester.pumpAndSettle();
    expect(player.told.last, 'pause');
    player.shows(sound, silenced: true, phase: PlayerPhase.paused);
    await tester.pumpAndSettle();
    expect(find.byIcon(Icons.play_arrow_rounded), findsOneWidget);
    await tester.tap(find.byKey(const ValueKey('player-play')));
    expect(player.told.sublist(player.told.length - 2), ['hear', 'play']);
    await tester.pump(const Duration(seconds: 40));
  });

  testWidgets('with nothing taken the node\'s reason is shown, and no player is made', (tester) async {
    final (players, _) = await open(tester, const Playback(choices: [original], why: 'this node has no converter'));
    expect(players.made, isEmpty);
    expect(find.text('this node has no converter'), findsOneWidget);

    // Over words with a button the bars are held: no tap takes them off.
    final back = find.byTooltip(strings.back).hitTestable();
    await tester.tapAt(const Offset(195, 300));
    await tester.pumpAndSettle();
    expect(back, findsOneWidget);
  });

  testWidgets('an item whose codecs nobody knows plays as it is where the device plays its container', (tester) async {
    const bare = PlaybackChoice(how: 'original', format: 'x/film', url: '$node/original');
    const answer = Playback(choices: [bare], why: 'its codecs are not known');
    final (players, _) = await open(tester, answer);
    expect(players.last.told, ['open original begin at 3000000']);
    await tester.pumpWidget(const SizedBox());
    final (none, _) = await open(tester, answer, plays: (_, format) => format == 'x/film' ? Plays.no : Plays.yes);
    expect(none.made, isEmpty);
    expect(find.text('its codecs are not known'), findsOneWidget);
  });

  const spoken = Playback(
    choices: [original, sound, picture],
    sounds: [
      MediaTrack(kind: MediaTrack.sound, language: 'es', isDefault: true),
      MediaTrack(kind: MediaTrack.sound, language: 'fre'),
    ],
  );
  List<int?> sounds(FakeApi api) => [for (final ask in api.playbackAsks) ask.sound];

  testWidgets('the sound an account prefers is asked for, and an item starts where it was left all the same', (
    tester,
  ) async {
    final (players, api) = await open(
      tester,
      spoken,
      at: 90000,
      record: {
        'sound': {'language': 'fr'},
      },
    );
    expect(sounds(api), [null, 1]);
    expect(players.last.told, ['open sound picture start 0:01:30.000000 begin at 3000000']);
    await tester.pump(const Duration(seconds: 40));
  });

  testWidgets('a sound picked goes on in what the player opens next, by language, and not past it', (tester) async {
    const parts = [
      Chapter(
        title: 'One',
        selector: Selector(kind: Selector.units, value: '0-1'),
      ),
      Chapter(
        title: 'Two',
        selector: Selector(kind: Selector.units, value: '2-3'),
      ),
    ];
    final (players, api) = await open(tester, spoken, chapters: parts);
    players.last.shows(sound);
    await tester.pumpAndSettle();
    await pick(tester, 'play-sound:1');
    expect(sounds(api), [null, 1]);

    // The same two the other way round: the language is what is matched.
    api.playbacks['v'] = Playback(choices: spoken.choices, sounds: spoken.sounds.reversed.toList());
    players.last.shows(sound);
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('player-chapters')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('chapter-row:1')));
    await tester.pumpAndSettle();
    expect(sounds(api), [null, 1, null, 0]);
    await tester.pumpWidget(const SizedBox());

    final (_, after) = await open(tester, spoken);
    expect(sounds(after), [null]);
    await tester.pump(const Duration(seconds: 40));
  });
}
