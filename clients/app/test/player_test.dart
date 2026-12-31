import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/player/desk.dart';
import 'package:areyto_app/player/outside.dart';
import 'package:areyto_app/player/player_page.dart';
import 'package:areyto_app/player/reader.dart';
import 'package:areyto_app/strings.dart';
import 'package:areyto_app/targets/pages.dart';
import 'package:areyto_app/targets/picture.dart';
import 'package:areyto_app/targets/registry.dart';
import 'package:areyto_app/targets/system.dart';
import 'package:areyto_app/theme.dart';
import 'package:caney/caney.dart' show PlayingInfo, PlayingKeys, WindowFullscreen;
import 'package:caney/playback.dart';
import 'package:caney_player/caney_player.dart';
import 'package:caney_player/testing.dart';
import 'package:flutter/gestures.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/fake_api.dart';
import 'support/player.dart';

/// The player the page plays through, as a stand-in a test drives.
class Film {
  Film(this.players, this.choice);

  final Players players;
  final PlaybackChoice choice;

  StandInPlayer get player => players.last;

  /// What it was asked to do since it was opened.
  List<String> get told => [
    for (final ask in player.told)
      if (!ask.startsWith('open')) ask,
  ];

  void at(Duration position) => player.at(position);

  void paused() => player.shows(choice, phase: PlayerPhase.paused);

  void plays() => player.shows(choice);
}

/// A window that fills the screen when asked, unless it [refuses].
class FakeFullscreen extends ValueNotifier<bool> implements WindowFullscreen {
  FakeFullscreen({this.refuses = false}) : super(false);

  final bool refuses;
  final List<bool> asked = [];

  @override
  void request(bool on, {Object? display}) {
    asked.add(on);
    if (!refuses) value = on;
  }
}

/// A system that remembers what it was told and asked for.
class FakeSystem implements PlayerSystem {
  final List<String> told = [];
  int awake = 0;
  PlayingInfo? info;
  PlayingKeys? keys;

  @override
  VoidCallback keepAwake(String why) {
    awake++;
    return () => awake--;
  }

  @override
  void show(PlayingInfo info, PlayingKeys keys) {
    this.info = info;
    this.keys = keys;
    told.add('show ${info.title}');
  }

  @override
  void position({required Duration at, required Duration? length, required bool playing}) =>
      told.add('${playing ? 'plays' : 'paused'} ${at.inSeconds} of ${length?.inSeconds}');

  @override
  void clear() {
    keys = null;
    told.add('clear');
  }
}

/// Pages that say their number.
class NumberedPages implements PageSource {
  @override
  Widget page(BuildContext context, int index) => ColoredBox(color: Colors.white, child: Text('p$index'));
}

const List<Chapter> chapters = [
  Chapter(
    title: 'Opening',
    selector: Selector(kind: 'time', value: '0-600000'),
  ),
  Chapter(
    title: 'Middle',
    selector: Selector(kind: 'time', value: '600000-3000000'),
  ),
  Chapter(
    title: 'End',
    selector: Selector(kind: 'time', value: '3000000-'),
  ),
];

/// Forty chapters of a minute each: more than a list shows at once.
final List<Chapter> manyChapters = [
  for (var i = 0; i < 40; i++)
    Chapter(
      title: 'Part ${i + 1}',
      selector: Selector(kind: 'time', value: '${i * 60000}-${(i + 1) * 60000}'),
    ),
];

Finder byKey(String key) => find.byKey(ValueKey(key));

/// Whether the bars are there to be pressed: the arrow back comes and goes with them.
bool barsShown() => find.byTooltip(strings.back).hitTestable().evaluate().isNotEmpty;

/// Whether the keyboard is on the widget keyed [key].
bool focused(WidgetTester tester, String key) {
  final inside = find.descendant(of: byKey(key), matching: find.byWidgetPredicate((w) => w is Text || w is Icon));
  return Focus.of(tester.element(inside.first)).hasPrimaryFocus;
}

PlayerDesk desk(WidgetTester tester) => tester.widget<PlayerDeskScope>(find.byType(PlayerDeskScope)).desk;

/// Lets the bars' time over a moving picture pass.
Future<void> waitOut(WidgetTester tester) async {
  await tester.pump(const Duration(seconds: 4));
  await tester.pumpAndSettle();
}

Future<void> key(WidgetTester tester, LogicalKeyboardKey key) async {
  await tester.sendKeyEvent(key);
  await tester.pumpAndSettle();
}

/// The app's Back: the system's, or a remote's where it is the system's.
Future<void> systemBack(WidgetTester tester) async {
  await tester.binding.handlePopRoute();
  await tester.pumpAndSettle();
}

void sized(WidgetTester tester, Size size) {
  tester.view.physicalSize = size;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
}

/// Shows [page], over a page to go back to when [pushed].
Future<void> show(WidgetTester tester, Widget page, {bool pushed = false}) async {
  await tester.pumpWidget(
    MaterialApp(
      theme: mediaTheme(),
      home: !pushed
          ? page
          : Builder(
              builder: (context) => TextButton(
                onPressed: () => Navigator.of(context).push(MaterialPageRoute<void>(builder: (_) => page)),
                child: const Text('under'),
              ),
            ),
    ),
  );
  if (pushed) await tester.tap(find.text('under'));
  await tester.pumpAndSettle();
}

Future<Film> play(
  WidgetTester tester, {
  Size size = const Size(390, 844),
  WindowFullscreen? window,
  FakeSystem? system,
  String format = 'video/x-moving',
  List<Chapter>? marks,
  bool pushed = false,
}) async {
  sized(tester, size);
  final players = standInPlayers();
  final item = fakeItem(
    'v',
    'broad',
    format: format,
    shape: const Shape(temporality: 'recorded', structure: 'stream', stream: StreamShape(durationMs: 6000000)),
  );
  final api = FakeApi(items: [item]);
  final film = Film(
    players,
    PlaybackChoice(how: 'original', format: format, url: 'http://node.invalid/api/v1/items/v/stream', takes: true),
  );
  await show(
    tester,
    PlayerPage(
      item: item,
      api: api,
      registry: TargetRegistry([SystemTarget()]),
      chapters: marks ?? chapters,
      fullscreenOf: (_) => window,
      system: system ?? FakeSystem(),
    ),
    pushed: pushed,
  );
  film.plays();
  await tester.pumpAndSettle();
  return film;
}

/// The player on a sequence of six pages.
Future<void> read(WidgetTester tester) async {
  sized(tester, const Size(800, 600));
  final item = fakeItem(
    'b',
    'even',
    shape: const Shape(
      temporality: 'static',
      structure: 'sequence',
      sequence: SequenceShape(count: 6, spreads: 'none'),
    ),
  );
  await show(
    tester,
    PlayerPage(
      item: item,
      api: FakeApi(items: [item]),
      registry: TargetRegistry([
        PagesTarget([(_) => NumberedPages()]),
      ]),
    ),
  );
}

void main() {
  test('the chapter a time falls in, by the chapters\' starts', () {
    expect(chapterAt(chapters, Duration.zero), 0);
    expect(chapterAt(chapters, const Duration(minutes: 30)), 1);
    expect(chapterAt(chapters, const Duration(hours: 2)), 2);
    expect(chapterMarks(chapters), [Duration.zero, const Duration(minutes: 10), const Duration(minutes: 50)]);
  });

  testWidgets('the bars go after their time while a film plays, stay while it is paused, and a tap brings them back', (
    tester,
  ) async {
    final system = FakeSystem();
    final film = await play(tester, system: system);
    expect(find.byType(PictureSurface), findsOneWidget);
    expect(barsShown(), isTrue);
    await tester.pump(const Duration(seconds: 2));
    expect(barsShown(), isTrue, reason: 'not before their time');
    await tester.pump(const Duration(seconds: 2));
    await tester.pumpAndSettle();
    expect(barsShown(), isFalse);
    expect(byKey('player-play').hitTestable(), findsNothing);

    await tester.tap(byKey('player-surface'));
    await tester.pumpAndSettle();
    expect(barsShown(), isTrue);
    await tester.tap(byKey('player-play'));
    await tester.pump();
    expect(film.told, ['pause']);
    film.paused();
    await tester.pump(const Duration(seconds: 10));
    await tester.pumpAndSettle();
    expect(barsShown(), isTrue, reason: 'paused, they stay');

    system.keys!.play!();
    expect(film.told.last, 'play');
    film.plays();
    await waitOut(tester);
    expect(barsShown(), isFalse);
    system.keys!.pause!();
    expect(film.told.last, 'pause');
    film.paused();
    await tester.pumpAndSettle();
    expect(barsShown(), isTrue, reason: 'paused by the system\'s key, they come back');
  });

  testWidgets('the bars are dark over a picture', (tester) async {
    await play(tester);
    final ground = tester.widget<Material>(
      find.ancestor(of: byKey('player-play'), matching: find.byType(Material)).first,
    );
    expect(ground.color!.computeLuminance(), lessThan(0.1));
    expect(ground.color!.a, lessThan(1), reason: 'the picture shows through');
  });

  testWidgets('over a sound and a page the bars go only by a tap', (tester) async {
    await play(tester, format: 'audio/x-any');
    expect(byKey('sound-picture'), findsOneWidget);
    await tester.pump(const Duration(seconds: 10));
    await tester.pumpAndSettle();
    expect(barsShown(), isTrue, reason: 'a sound');
    await tester.tapAt(const Offset(195, 300));
    await tester.pumpAndSettle();
    expect(barsShown(), isFalse);

    await tester.pumpWidget(const SizedBox());
    await read(tester);
    await tester.pump(const Duration(seconds: 10));
    await tester.pumpAndSettle();
    expect(barsShown(), isTrue, reason: 'a page');
    await tester.tapAt(const Offset(400, 300));
    await tester.pumpAndSettle();
    expect(barsShown(), isFalse);
  });

  testWidgets('a mouse at rest over the bars keeps them, and a move brings them back', (tester) async {
    await play(tester, size: const Size(1440, 900));
    final mouse = await tester.createGesture(kind: PointerDeviceKind.mouse);
    addTearDown(mouse.removePointer);
    await mouse.addPointer(location: const Offset(700, 450));
    await mouse.moveTo(tester.getCenter(byKey('player-play')));
    await tester.pump(const Duration(seconds: 10));
    await tester.pumpAndSettle();
    expect(barsShown(), isTrue, reason: 'the mouse is over them');

    await mouse.moveTo(const Offset(700, 450));
    await waitOut(tester);
    expect(barsShown(), isFalse);
    await mouse.moveTo(const Offset(720, 450));
    await tester.pumpAndSettle();
    expect(barsShown(), isTrue);
  });

  testWidgets('the system is told what plays, its keys drive it, and the screen stays on while a picture moves', (
    tester,
  ) async {
    final system = FakeSystem();
    final film = await play(tester, system: system);
    expect(system.told.sublist(system.told.length - 2), ['show ${system.info!.title}', 'plays 0 of 6000']);
    expect(system.awake, 1);
    system.told.clear();

    film.at(const Duration(seconds: 1));
    await tester.pump();
    expect(system.told, isEmpty, reason: 'the system counts on by itself');

    system.keys!.skip!(system.keys!.skipForward);
    expect(film.told, ['seek 0:00:31.000000']);
    film.at(const Duration(seconds: 31));
    expect(system.told.last, 'plays 31 of 6000');
    system.keys!.seek!(const Duration(minutes: 50));
    expect(film.told.last, 'seek 0:50:00.000000');
    film.at(const Duration(minutes: 50));
    expect(system.told.last, 'plays 3000 of 6000');

    system.keys!.pause!();
    film.paused();
    await tester.pump();
    expect(system.told.last, 'paused 3000 of 6000');
    expect(system.awake, 0, reason: 'a paused picture lets the screen go off');
    system.keys!.play!();
    film.plays();
    await tester.pump();
    expect(system.awake, 1);

    await tester.pumpWidget(const SizedBox());
    expect(system.told.last, 'clear');
    expect(system.awake, 0);
  });

  testWidgets('sound alone has the keys and lets the screen go off', (tester) async {
    final system = FakeSystem();
    await play(tester, system: system, format: 'audio/x-any');
    expect(system.keys?.pause, isNotNull);
    expect(system.awake, 0);
  });

  testWidgets('what cannot be sought has no keys to move in it, and nothing playing takes the keys off', (
    tester,
  ) async {
    final system = FakeSystem();
    final player = StandInPlayer()
      ..show(const PlayerState(phase: PlayerPhase.playing, can: {PlayerAction.pause}))
      ..at(const Duration(seconds: 5));
    final desk = PlayerDesk()..take(player);
    final outside = PlayerOutside(system: system, desk: desk);
    void tell() => outside.tell(
      opened: 0,
      info: () => const PlayingInfo(title: 'Now'),
      awake: true,
      why: 'a test',
    );
    tell();
    expect(system.keys!.play, isNotNull);
    expect(system.keys!.skip, isNull);
    expect(system.keys!.seek, isNull);
    player.show(
      const PlayerState(
        phase: PlayerPhase.playing,
        length: Duration(minutes: 1),
        can: {PlayerAction.pause, PlayerAction.seek},
      ),
    );
    tell();
    expect(system.keys!.seek, isNotNull, reason: 'the length came later');
    desk.stop();
    tell();
    expect(system.told.last, 'clear');
    outside.dispose();
    desk.dispose();
    expect(system.told.where((t) => t == 'clear'), hasLength(1));
    expect(system.awake, 0);
  });

  testWidgets('the scrubber marks each chapter, and the list from the foot of a phone jumps to one', (tester) async {
    final film = await play(tester);
    final scrubber = tester.widget<ChapterScrubber>(find.byType(ChapterScrubber));
    expect(scrubber.marks, hasLength(3));
    expect(find.text('Opening'), findsOneWidget, reason: 'the chapter playing is named over the scrubber');

    await tester.tap(byKey('player-chapters'));
    await tester.pumpAndSettle();
    expect(tester.getRect(byKey('chapter-row:0')).width, 390);
    expect(tester.getRect(byKey('chapter-row:2')).bottom, greaterThan(700), reason: 'from the foot');
    await tester.tap(byKey('chapter-row:2'));
    await tester.pumpAndSettle();
    expect(film.told, ['seek 0:50:00.000000']);
    film.at(const Duration(minutes: 50));
    await tester.pump();
    expect(byKey('chapter-row:2'), findsNothing);
    expect(find.text('End'), findsOneWidget);
  });

  testWidgets('a list lies at the side of a wide window, the row that is on marked, focused and in sight', (
    tester,
  ) async {
    final film = await play(tester, size: const Size(1440, 900), marks: manyChapters);
    final surface = tester.element(find.byType(PictureSurface));
    film.at(const Duration(minutes: 30, seconds: 5));
    await tester.tap(byKey('player-chapters'));
    await tester.pumpAndSettle();
    expect(tester.element(find.byType(PictureSurface)), same(surface), reason: 'a list builds no player again');
    final on = byKey('chapter-row:30');
    expect(on.hitTestable(), findsOneWidget, reason: 'in sight');
    expect(tester.widget<ListTile>(on).selected, isTrue);
    expect(focused(tester, 'chapter-row:30'), isTrue);
    expect(tester.getRect(on).left, greaterThanOrEqualTo(1440 - 360));

    // Narrowed, the list goes to the foot, and the player stays what it was.
    tester.view.physicalSize = const Size(500, 900);
    await tester.pumpAndSettle();
    expect(tester.getRect(on).left, 0);
    expect(tester.element(find.byType(PictureSurface)), same(surface), reason: 'a resize builds no player again');
    tester.view.physicalSize = const Size(1440, 900);
    await tester.pumpAndSettle();

    // Under a list the bars stay, however long.
    await tester.pump(const Duration(seconds: 10));
    await tester.tapAt(const Offset(200, 450));
    await tester.pumpAndSettle();
    expect(on, findsNothing, reason: 'a tap outside closes it');
    expect(barsShown(), isTrue);
    expect(tester.element(find.byType(PictureSurface)), same(surface));
    await waitOut(tester);
    expect(barsShown(), isFalse);
    expect(tester.element(find.byType(PictureSurface)), same(surface));
  });

  testWidgets('how it plays is a list with what is on focused, gone when there is nothing to pick any more', (
    tester,
  ) async {
    await play(tester, size: const Size(1440, 900));
    final surface = tester.element(find.byType(PictureSurface));
    final picked = <PlayPick>[];
    PlayOptions options(PlayPick on) => PlayOptions(picked: on, onPick: picked.add, heights: const [720, 480]);
    desk(tester).options = options(const PlayPick(height: 480));
    await tester.pumpAndSettle();

    await tester.tap(byKey('player-options'));
    await tester.pumpAndSettle();
    expect(tester.element(find.byType(PictureSurface)), same(surface), reason: 'a list builds no player again');
    expect(tester.widget<ListTile>(byKey('play-height:480')).selected, isTrue);
    expect(focused(tester, 'play-height:480'), isTrue);
    await tester.tap(byKey('play-height:720'));
    await tester.pumpAndSettle();
    expect(picked.single.height, 720);
    expect(byKey('play-height:720'), findsNothing);
    expect(tester.element(find.byType(PictureSurface)), same(surface));

    await tester.tap(byKey('player-options'));
    await tester.pumpAndSettle();
    desk(tester).options = null;
    await tester.pumpAndSettle();
    expect(byKey('play-height:720'), findsNothing);
    expect(byKey('player-options'), findsNothing);
    expect(barsShown(), isTrue);
    expect(tester.element(find.byType(PictureSurface)), same(surface));
  });

  testWidgets('a remote alone: OK brings the bars with the focus on play, arrows reach a list, and Back closes it, '
      'then the bars, then leaves', (tester) async {
    final film = await play(tester, size: const Size(960, 540), pushed: true);
    film.at(const Duration(minutes: 20));
    await waitOut(tester);
    expect(barsShown(), isFalse);

    await key(tester, LogicalKeyboardKey.select);
    expect(barsShown(), isTrue);
    expect(focused(tester, 'player-play'), isTrue);
    expect(film.told, isEmpty, reason: 'the press that brings them presses nothing');
    await waitOut(tester);
    expect(barsShown(), isFalse, reason: 'they go by themselves with the focus in them');
    await key(tester, LogicalKeyboardKey.select);
    expect(barsShown(), isTrue);
    expect(focused(tester, 'player-play'), isTrue);
    expect(film.told, isEmpty);

    await key(tester, LogicalKeyboardKey.arrowUp);
    for (var i = 0; i < 4 && !focused(tester, 'player-chapters'); i++) {
      await key(tester, LogicalKeyboardKey.arrowRight);
    }
    expect(focused(tester, 'player-chapters'), isTrue);
    await key(tester, LogicalKeyboardKey.select);
    expect(focused(tester, 'chapter-row:1'), isTrue);

    await systemBack(tester);
    expect(byKey('chapter-row:1'), findsNothing);
    expect(barsShown(), isTrue);
    expect(focused(tester, 'player-chapters'), isTrue);
    await systemBack(tester);
    expect(barsShown(), isFalse);
    expect(find.byType(PlayerPage), findsOneWidget);
    await systemBack(tester);
    expect(find.byType(PlayerPage), findsNothing);
  });

  testWidgets('Escape closes a list, then the bars, then leaves, as Back does', (tester) async {
    await play(tester, size: const Size(960, 540), pushed: true);
    await waitOut(tester);
    await key(tester, LogicalKeyboardKey.select);
    await key(tester, LogicalKeyboardKey.arrowUp);
    for (var i = 0; i < 4 && !focused(tester, 'player-chapters'); i++) {
      await key(tester, LogicalKeyboardKey.arrowRight);
    }
    await key(tester, LogicalKeyboardKey.select);
    await key(tester, LogicalKeyboardKey.escape);
    expect(byKey('chapter-row:1'), findsNothing);
    expect(barsShown(), isTrue);
    await key(tester, LogicalKeyboardKey.escape);
    expect(barsShown(), isFalse);
    expect(find.byType(PlayerPage), findsOneWidget);
    await key(tester, LogicalKeyboardKey.escape);
    expect(find.byType(PlayerPage), findsNothing);
  });

  testWidgets('a still makes no player', (tester) async {
    final players = standInPlayers();
    sized(tester, const Size(390, 844));
    final item = fakeItem('one', 'even', format: 'image/png');
    await show(
      tester,
      PlayerPage(
        item: item,
        api: FakeApi(items: [item]),
        registry: TargetRegistry([SystemTarget(), const PictureTarget()]),
      ),
    );
    expect(players.made, isEmpty);
    await tester.pumpWidget(const SizedBox());
    await read(tester);
    expect(players.made, isEmpty, reason: 'nor do pages');
  });

  testWidgets('arrows walk the bar at the foot from end to end, never onto the player behind it', (tester) async {
    await play(tester, size: const Size(1280, 720), window: FakeFullscreen());
    await waitOut(tester);
    await key(tester, LogicalKeyboardKey.select);
    await key(tester, LogicalKeyboardKey.arrowRight);
    await key(tester, LogicalKeyboardKey.arrowRight);
    expect(focused(tester, 'player-fullscreen'), isTrue);
    await key(tester, LogicalKeyboardKey.arrowLeft);
    await key(tester, LogicalKeyboardKey.arrowLeft);
    expect(focused(tester, 'player-play'), isTrue);
  });

  testWidgets('a remote whose OK types Enter has the bars with the focus on play too', (tester) async {
    final film = await play(tester, size: const Size(960, 540));
    await waitOut(tester);
    await key(tester, LogicalKeyboardKey.enter);
    expect(focused(tester, 'player-play'), isTrue);
    await key(tester, LogicalKeyboardKey.enter);
    expect(film.told, ['pause']);
  });

  testWidgets('a reader turns its pages by the arrows, with the bars or without, and OK brings the bars', (
    tester,
  ) async {
    await read(tester);
    expect(byKey('page:0'), findsOneWidget);
    await key(tester, LogicalKeyboardKey.arrowRight);
    expect(byKey('page:1'), findsOneWidget);
    await key(tester, LogicalKeyboardKey.arrowLeft);
    expect(byKey('page:0'), findsOneWidget);

    await tester.tapAt(const Offset(400, 300));
    await tester.pumpAndSettle();
    expect(barsShown(), isFalse);
    await key(tester, LogicalKeyboardKey.arrowRight);
    expect(byKey('page:1'), findsOneWidget);
    expect(barsShown(), isFalse, reason: 'the arrow was the reader\'s');

    await key(tester, LogicalKeyboardKey.select);
    expect(barsShown(), isTrue);
    expect(byKey('page:1'), findsOneWidget);
  });

  testWidgets('the arrow at the top leaves at once', (tester) async {
    await play(tester, pushed: true);
    await key(tester, LogicalKeyboardKey.select);
    await tester.tap(find.byTooltip(strings.back));
    await tester.pumpAndSettle();
    expect(find.byType(PlayerPage), findsNothing);
  });

  testWidgets('a player closed with a list open leaves no timer or frame behind', (tester) async {
    await play(tester);
    await tester.tap(byKey('player-chapters'));
    await tester.pump(const Duration(milliseconds: 50));
    await tester.pumpWidget(const SizedBox());
    await tester.pump();
    expect(tester.binding.transientCallbackCount, 0);
  });

  testWidgets('the full screen button fills the screen and gives it back, and leaving the player does too', (
    tester,
  ) async {
    final window = FakeFullscreen();
    await play(tester, window: window);
    final surface = tester.element(find.byType(PictureSurface));
    final button = byKey('player-fullscreen');
    expect(find.descendant(of: button, matching: find.byIcon(Icons.fullscreen)), findsOneWidget);

    await tester.tap(button);
    await tester.pumpAndSettle();
    expect(window.asked, [true]);
    expect(tester.element(find.byType(PictureSurface)), same(surface), reason: 'full screen builds no player again');
    expect(find.descendant(of: button, matching: find.byIcon(Icons.fullscreen_exit)), findsOneWidget);
    await tester.tap(button);
    await tester.pumpAndSettle();
    expect(window.asked, [true, false]);

    // Left by the person's own key, the button says so.
    await tester.tap(button);
    window.value = false;
    await tester.pumpAndSettle();
    expect(find.descendant(of: button, matching: find.byIcon(Icons.fullscreen)), findsOneWidget);

    await tester.tap(button);
    await tester.pumpAndSettle();
    await tester.pumpWidget(const SizedBox());
    expect(window.value, isFalse, reason: 'the page asked for it, so it gives it back');
  });

  testWidgets('a screen that was full already stays so when the player goes', (tester) async {
    final window = FakeFullscreen()..value = true;
    await play(tester, window: window);
    await tester.pumpWidget(const SizedBox());
    expect(window.asked, isEmpty);
  });

  testWidgets('a window that refuses keeps the button as it was, and one that has none shows none', (tester) async {
    final window = FakeFullscreen(refuses: true);
    await play(tester, window: window);
    await tester.tap(byKey('player-fullscreen'));
    await tester.pumpAndSettle();
    expect(find.byIcon(Icons.fullscreen), findsOneWidget);

    await tester.pumpWidget(const SizedBox());
    await play(tester);
    expect(byKey('player-fullscreen'), findsNothing);
  });

  testWidgets('where the window has no full screen the button asks the player for its own, where it offers one', (
    tester,
  ) async {
    final film = await play(tester);
    expect(byKey('player-fullscreen'), findsNothing);
    film.player.fullscreened(false);
    await tester.pumpAndSettle();
    await tester.tap(byKey('player-fullscreen'));
    expect(film.told.last, 'requestPictureFullscreen true');
    film.player.fullscreened(true);
    await tester.pumpAndSettle();
    expect(find.byIcon(Icons.fullscreen_exit), findsOneWidget);
    await tester.tap(byKey('player-fullscreen'));
    expect(film.told.last, 'requestPictureFullscreen false');
  });

  testWidgets('a tap on the scrubber seeks to where it falls', (tester) async {
    final film = await play(tester, size: const Size(1440, 900));
    final box = tester.getRect(byKey('scrubber'));
    await tester.tapAt(Offset(box.left + 16 + (box.width - 32) / 2, box.center.dy));
    await tester.pump();
    expect(film.told, ['seek 0:50:00.000000'], reason: 'half of 100 minutes');
  });

  testWidgets('over a still the bars stay until a tap in the middle, which shows them again; the set steps on', (
    tester,
  ) async {
    sized(tester, const Size(390, 844));
    final set = [
      for (final n in ['one', 'two', 'three']) fakeItem(n, 'even', title: 'Still $n', format: 'image/png'),
    ];
    final still = FakeFullscreen();
    await show(
      tester,
      PlayerPage(
        item: set[1],
        api: FakeApi(items: set),
        registry: const TargetRegistry([PictureTarget()]),
        set: set,
        fullscreenOf: (_) => still,
      ),
    );
    await tester.pump(const Duration(seconds: 10));
    await tester.pumpAndSettle();
    expect(barsShown(), isTrue, reason: 'no time takes them off a still');
    expect(byKey('still-retry'), findsOneWidget, reason: 'a picture that fails says so');

    // Two fingers moving apart are the still's zoom, and no tap.
    final left = await tester.startGesture(const Offset(150, 250));
    final right = await tester.startGesture(const Offset(240, 250));
    await left.moveBy(const Offset(-80, 0));
    await right.moveBy(const Offset(80, 0));
    await left.up();
    await right.up();
    await tester.pumpAndSettle();
    final viewer = tester.widget<InteractiveViewer>(find.byType(InteractiveViewer));
    expect(viewer.transformationController!.value.getMaxScaleOnAxis(), greaterThan(1));
    expect(barsShown(), isTrue);

    // Beside the middle a tap is the picture's own.
    await tester.tapAt(const Offset(20, 200));
    await tester.pumpAndSettle();
    expect(barsShown(), isTrue);
    await tester.tapAt(const Offset(195, 300));
    await tester.pumpAndSettle();
    expect(barsShown(), isFalse);
    await tester.tapAt(const Offset(195, 300));
    await tester.pumpAndSettle();
    expect(barsShown(), isTrue, reason: 'Back is never lost');

    expect(find.text('Still two'), findsOneWidget);
    await tester.tap(find.byTooltip(strings.next));
    await tester.pumpAndSettle();
    expect(find.text('Still three'), findsOneWidget);
    expect(find.byTooltip(strings.next), findsNothing, reason: 'the last of the set');
    await tester.tap(find.byTooltip(strings.previous));
    await tester.pumpAndSettle();
    expect(find.text('Still two'), findsOneWidget);
  });
}
