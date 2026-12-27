import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/player/control.dart';
import 'package:areyto_app/player/outside.dart';
import 'package:areyto_app/player/player_page.dart';
import 'package:areyto_app/strings.dart';
import 'package:areyto_app/targets/picture.dart';
import 'package:areyto_app/targets/platform_viewers.dart';
import 'package:areyto_app/targets/registry.dart';
import 'package:areyto_app/targets/system.dart';
import 'package:areyto_app/theme.dart';
import 'package:caney/caney.dart' show PlayingInfo, PlayingKeys, WindowFullscreen;
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/fake_api.dart';

/// A platform player that plays anything, takes the page's control and remembers what it was told.
class FakeViewers implements PlatformViewers {
  MediaControl? control;
  final List<String> told = [];
  Duration? started;

  @override
  bool plays(String? format) => true;

  @override
  bool hosts(String? format) => true;

  @override
  List<String> get takes => const [];

  @override
  int? get linkKbps => null;

  @override
  Widget player(
    String url, {
    String? format,
    Duration? start,
    PositionCallback? onPosition,
    MediaControl? control,
    ValueChanged<String>? onFailed,
    List<PlaySize> sizes = const [],
  }) {
    started = start;
    this.control = control;
    // As a browser's element does, the player takes the control once it is made, after the frame that drew it.
    if (control != null) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        control.attach(
          play: () {
            told.add('play');
            control.report(position: control.position, playing: true);
          },
          pause: () {
            told.add('pause');
            control.report(position: control.position, playing: false);
          },
          seek: (to) => told.add('seek ${to.inSeconds}'),
        );
        control.report(position: start ?? Duration.zero, duration: const Duration(minutes: 100), playing: true);
      });
    }
    return const ColoredBox(key: ValueKey('fake-player'), color: Colors.black);
  }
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

Future<FakeViewers> play(
  WidgetTester tester, {
  Size size = const Size(390, 844),
  WindowFullscreen? window,
  FakeSystem? system,
  String format = 'x/moving',
}) async {
  tester.view.physicalSize = size;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  final viewers = FakeViewers();
  final item = fakeItem(
    'v',
    'broad',
    format: format,
    shape: const Shape(temporality: 'recorded', structure: 'stream', stream: StreamShape(durationMs: 6000000)),
  );
  await tester.pumpWidget(
    MaterialApp(
      theme: mediaTheme(),
      home: PlayerPage(
        item: item,
        api: FakeApi(items: [item]),
        registry: TargetRegistry([SystemTarget(viewers: viewers)]),
        chapters: chapters,
        fullscreenOf: (_) => window,
        system: system ?? FakeSystem(),
      ),
    ),
  );
  await tester.pumpAndSettle();
  return viewers;
}

double controlsOpacity(WidgetTester tester) =>
    tester.widget<AnimatedOpacity>(find.byKey(const ValueKey('player-controls'))).opacity;

void main() {
  test('the chapter a time falls in, by the chapters\' starts', () {
    expect(chapterAt(chapters, Duration.zero), 0);
    expect(chapterAt(chapters, const Duration(minutes: 30)), 1);
    expect(chapterAt(chapters, const Duration(hours: 2)), 2);
    expect(chapterMarks(chapters), [Duration.zero, const Duration(minutes: 10), const Duration(minutes: 50)]);
  });

  testWidgets('the page\'s controls drive the player, hide while it plays and come back on a tap', (tester) async {
    final viewers = await play(tester);
    expect(find.byKey(const ValueKey('fake-player')), findsOneWidget);
    expect(viewers.control, isNotNull, reason: 'the page handed the player its control');
    expect(controlsOpacity(tester), 1);

    await tester.pump(const Duration(seconds: 4));
    await tester.pumpAndSettle();
    expect(controlsOpacity(tester), 0, reason: 'hidden while it plays');

    await tester.tap(find.byKey(const ValueKey('player-surface')));
    await tester.pumpAndSettle();
    expect(controlsOpacity(tester), 1);

    await tester.tap(find.byKey(const ValueKey('player-play')));
    await tester.pump();
    expect(viewers.told, ['pause']);
    await tester.pump(const Duration(seconds: 4));
    await tester.pumpAndSettle();
    expect(controlsOpacity(tester), 1, reason: 'paused, they stay');
  });

  testWidgets('the system is told what plays, its keys drive it, and the screen stays on while a picture moves', (
    tester,
  ) async {
    final system = FakeSystem();
    final viewers = await play(tester, system: system);
    expect(system.told.sublist(system.told.length - 2), ['show ${system.info!.title}', 'plays 0 of 6000']);
    expect(system.awake, 1);
    system.told.clear();

    viewers.control!.report(position: const Duration(seconds: 1), playing: true);
    expect(system.told, isEmpty, reason: 'the system counts on by itself');

    system.keys!.skip!(system.keys!.skipForward);
    expect(viewers.told, ['seek 31']);
    expect(system.told.last, 'plays 31 of 6000');
    system.keys!.seek!(const Duration(minutes: 50));
    expect(system.told.last, 'plays 3000 of 6000');

    system.keys!.pause!();
    expect(system.told.last, 'paused 3000 of 6000');
    expect(system.awake, 0, reason: 'a paused picture lets the screen go off');
    system.keys!.play!();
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

  testWidgets('what has no length has no keys to move in it, and nothing playing takes the keys off', (tester) async {
    final system = FakeSystem();
    final control = MediaControl()..attach(play: () {}, pause: () {}, seek: (_) {});
    final outside = PlayerOutside(system: system, control: control);
    void tell() => outside.tell(
      opened: 0,
      info: () => const PlayingInfo(title: 'Now'),
      awake: true,
      why: 'a test',
    );
    control.report(position: const Duration(seconds: 5), playing: true);
    tell();
    expect(system.keys!.play, isNotNull);
    expect(system.keys!.skip, isNull);
    expect(system.keys!.seek, isNull);
    control.report(position: const Duration(seconds: 5), duration: const Duration(minutes: 1), playing: true);
    tell();
    expect(system.keys!.seek, isNotNull, reason: 'the length came later');
    control.stop();
    tell();
    expect(system.told.last, 'clear');
    outside.dispose();
    expect(system.told.where((t) => t == 'clear'), hasLength(1));
    expect(system.awake, 0);
  });

  testWidgets('the scrubber marks each chapter, and the list jumps to one', (tester) async {
    final viewers = await play(tester);
    final scrubber = tester.widget<ChapterScrubber>(find.byType(ChapterScrubber));
    expect(scrubber.marks, hasLength(3));
    expect(find.text('Opening'), findsOneWidget, reason: 'the chapter playing is named over the scrubber');

    await tester.tap(find.byKey(const ValueKey('player-chapters')));
    await tester.pumpAndSettle();
    await tester.tap(find.byKey(const ValueKey('chapter-row:2')));
    await tester.pumpAndSettle();
    expect(viewers.told, ['seek 3000']);
    expect(find.text('End'), findsOneWidget);
  });

  testWidgets('the full screen button fills the screen and gives it back, and leaving the player does too', (
    tester,
  ) async {
    final window = FakeFullscreen();
    await play(tester, window: window);
    final button = find.byKey(const ValueKey('player-fullscreen'));
    expect(find.descendant(of: button, matching: find.byIcon(Icons.fullscreen)), findsOneWidget);

    await tester.tap(button);
    await tester.pumpAndSettle();
    expect(window.asked, [true]);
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
    await tester.tap(find.byKey(const ValueKey('player-fullscreen')));
    await tester.pumpAndSettle();
    expect(find.byIcon(Icons.fullscreen), findsOneWidget);

    await tester.pumpWidget(const SizedBox());
    await play(tester);
    expect(find.byKey(const ValueKey('player-fullscreen')), findsNothing);
  });

  testWidgets('a tap on the scrubber seeks to where it falls', (tester) async {
    final viewers = await play(tester, size: const Size(1440, 900));
    final box = tester.getRect(find.byKey(const ValueKey('scrubber')));
    await tester.tapAt(Offset(box.left + 16 + (box.width - 32) / 2, box.center.dy));
    await tester.pump();
    expect(viewers.told, ['seek 3000'], reason: 'half of 100 minutes');
  });

  testWidgets('over a still the bars stay until a tap in the middle, which shows them again; the set steps on', (
    tester,
  ) async {
    tester.view.physicalSize = const Size(390, 844);
    tester.view.devicePixelRatio = 1;
    addTearDown(tester.view.reset);
    final set = [
      for (final n in ['one', 'two', 'three']) fakeItem(n, 'even', title: 'Still $n', format: 'image/png'),
    ];
    final still = FakeFullscreen();
    await tester.pumpWidget(
      MaterialApp(
        theme: mediaTheme(),
        home: PlayerPage(
          item: set[1],
          api: FakeApi(items: set),
          registry: const TargetRegistry([PictureTarget()]),
          set: set,
          fullscreenOf: (_) => still,
        ),
      ),
    );
    await tester.pumpAndSettle();
    await tester.pump(const Duration(seconds: 10));
    await tester.pumpAndSettle();
    expect(controlsOpacity(tester), 1, reason: 'no timer hides them over a still');
    expect(find.byKey(const ValueKey('still-retry')), findsOneWidget, reason: 'a picture that fails says so');

    await tester.tap(find.byKey(const ValueKey('player-surface')));
    await tester.pumpAndSettle();
    expect(controlsOpacity(tester), 0);
    await tester.tap(find.byKey(const ValueKey('player-surface')));
    await tester.pumpAndSettle();
    expect(controlsOpacity(tester), 1, reason: 'Back is never lost');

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
