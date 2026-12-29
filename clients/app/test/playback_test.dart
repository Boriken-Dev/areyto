import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/player/control.dart';
import 'package:areyto_app/player/player_page.dart';
import 'package:areyto_app/player/sizes.dart';
import 'package:areyto_app/strings.dart';
import 'package:areyto_app/targets/platform_viewers.dart';
import 'package:areyto_app/targets/registry.dart';
import 'package:areyto_app/targets/system.dart';
import 'package:areyto_app/theme.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/fake_api.dart';

/// One player the page made: over which address, from where, and how it tells what happens to it.
class Made {
  Made(this.url, this.start, this.onPosition, this.onFailed, this.control);

  final String url;
  final Duration? start;
  final PositionCallback? onPosition;
  final ValueChanged<String>? onFailed;
  final MediaControl? control;
}

/// A browser that plays what [takes] says and nothing else.
class Browser implements PlatformViewers {
  Browser({this.playsAll = false, this.linkKbps});

  final bool playsAll;
  final List<Made> made = [];

  /// What was held, in order; null where it was left to move by itself again.
  final List<PlaySize?> held = [];

  @override
  final int? linkKbps;

  @override
  bool plays(String? format) => playsAll;

  @override
  bool hosts(String? format) => true;

  @override
  List<String> get takes => const ['x/playlist; codecs="a,b"'];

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
    made.add(Made(url, start, onPosition, onFailed, control));
    WidgetsBinding.instance.addPostFrameCallback((_) {
      control?.attach(play: () {}, pause: () {}, seek: (_) {});
      control?.report(position: start ?? Duration.zero, duration: const Duration(minutes: 100), playing: false);
      if (sizes.isNotEmpty) {
        control?.movesBetween(held.add);
        control?.reportSize(startingSize(sizes, linkKbps));
      }
    });
    return ColoredBox(key: ValueKey('player:$url'), color: Colors.black);
  }
}

const original = PlaybackChoice(how: 'original', format: 'x/film; codecs="a,z"', url: 'original');
const sound = PlaybackChoice(
  how: 'converted',
  format: 'x/playlist; codecs="a,b"',
  url: 'sound',
  takes: true,
  changes: ['sound converted from Z to B', 'sound mixed from 5.1 to stereo'],
);
const picture = PlaybackChoice(
  how: 'converted',
  format: 'x/playlist; codecs="a,b"',
  url: 'picture',
  takes: true,
  changes: ['picture converted from A to C'],
);
const small = PlaySize(name: 'Small', height: 480, rateKbps: 1500);
const medium = PlaySize(name: 'Medium', height: 720, rateKbps: 3000);
const own = PlaySize(height: 1080, rateKbps: 30000);
const several = PlaybackChoice(
  how: 'converted',
  format: 'x/playlist; codecs="a,b"',
  url: 'several',
  takes: true,
  sizes: [small, medium, own],
);
const tracks = [
  MediaTrack(kind: MediaTrack.sound, codec: 'z', language: 'es', channels: 6, isDefault: true),
  MediaTrack(kind: MediaTrack.sound, codec: 'z', name: 'Remarks', channels: 2),
];

Future<(Browser, FakeApi)> open(WidgetTester tester, Playback answer, {Browser? browser, int? at}) async {
  tester.view.physicalSize = const Size(390, 844);
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  final viewers = browser ?? Browser();
  final item = fakeItem(
    'v',
    'broad',
    format: 'x/film',
    shape: const Shape(temporality: 'recorded', structure: 'stream', stream: StreamShape(durationMs: 6000000)),
    state: at == null ? null : UserState(positionMs: at),
  );
  final api = FakeApi(items: [item])..playbacks['v'] = answer;
  await tester.pumpWidget(
    MaterialApp(
      theme: mediaTheme(),
      home: PlayerPage(
        item: item,
        api: api,
        registry: TargetRegistry([SystemTarget(viewers: viewers)]),
      ),
    ),
  );
  await tester.pumpAndSettle();
  return (viewers, api);
}

Future<void> pick(WidgetTester tester, String row) async {
  await tester.tap(find.byKey(const ValueKey('player-options')));
  await tester.pumpAndSettle();
  await tester.ensureVisible(find.byKey(ValueKey(row)));
  await tester.tap(find.byKey(ValueKey(row)));
  await tester.pumpAndSettle();
}

void main() {
  const both = Playback(choices: [original, sound, picture], sounds: tracks, height: 1080);

  test('the node is told each codec a player says yes to, and a playlist only where one is played', () {
    bool plays(String format) =>
        format == 'audio/mpeg' ||
        (format.startsWith('video/mp4;') &&
            (format.contains('avc1.64') || format.contains('"mp4a.40.2"') || format.contains('hvc1.1.')));
    expect(takesOf(plays), ['video/mp4; codecs="avc1.640034,mp4a.40.2"', 'audio/mpeg']);
    expect(
      takesOf(plays, playlists: plays).last,
      'application/vnd.apple.mpegurl; codecs="avc1.640034,mp4a.40.2"',
      reason: 'and a codec played in some of its forms only is not said',
    );
    expect(isPlaylist('application/vnd.apple.mpegurl; codecs="a"'), isTrue);
    expect(isPlaylist('video/mp4'), isFalse);
  });

  testWidgets('the first choice taken plays from the person\'s place, with a line of what is converted and why', (
    tester,
  ) async {
    final (browser, api) = await open(tester, both, at: 90000);
    expect(api.playbackAsks.single.takes, browser.takes);
    expect(browser.made.single.url, 'sound');
    expect(browser.made.single.start, const Duration(seconds: 90));
    expect(
      find.text(
        'Sound converted from Z to B, sound mixed from 5.1 to stereo, as this browser does not play it as it is',
      ),
      findsOneWidget,
    );
  });

  testWidgets('one that fails gives way to the next from the same place, and the last says why', (tester) async {
    final (browser, _) = await open(tester, both);
    browser.made.last.onPosition!(const Duration(seconds: 50), true);
    browser.made.last.onFailed!('broke');
    await tester.pumpAndSettle();
    expect(browser.made.last.url, 'picture');
    expect(browser.made.last.start, const Duration(seconds: 50));
    browser.made.last.onFailed!(strings.noPlaylistPlayer);
    await tester.pumpAndSettle();
    expect(find.text(strings.noPlaylistPlayer), findsOneWidget);
    expect(find.textContaining('hls.js'), findsOneWidget);
    // A failure told twice, or by a player already left, changes nothing.
    browser.made.first.onFailed!('late');
    await tester.pumpAndSettle();
    expect(find.text(strings.noPlaylistPlayer), findsOneWidget);
    await tester.tap(find.text(strings.retry));
    await tester.pumpAndSettle();
    expect(browser.made.last.url, 'sound');
    await tester.pump(const Duration(seconds: 40));
  });

  testWidgets('as it is, another sound track and a smaller picture are in the menu, and keep the place', (
    tester,
  ) async {
    final (browser, api) = await open(tester, both);
    browser.made.last.onPosition!(const Duration(seconds: 70), true);
    await pick(tester, 'play-original');
    expect(browser.made.last.url, 'original');
    expect(browser.made.last.start, const Duration(seconds: 70));
    expect(find.byKey(const ValueKey('player-note')), findsNothing, reason: 'nothing is converted');

    await pick(tester, 'play-sound:1');
    expect(api.playbackAsks.last.sound, 1);
    expect(browser.made.last.url, 'sound');
    await pick(tester, 'play-height:480');
    expect(api.playbackAsks.last.maxHeight, 480);
    expect(api.playbackAsks.last.sound, 1, reason: 'the track picked stays');
    expect(find.textContaining('as you asked'), findsOneWidget);

    await tester.tap(find.byKey(const ValueKey('player-options')));
    await tester.pumpAndSettle();
    expect(find.text('Spanish · Z · 5.1'), findsOneWidget);
    expect(find.text('Remarks · Z · Stereo'), findsOneWidget);
    expect(find.text('1080p'), findsNothing, reason: 'only what is smaller than it is');
    await pick2(tester);
    await tester.pump(const Duration(seconds: 40));
  });

  testWidgets('a player that moves between sizes says which plays, and holds one without starting again', (
    tester,
  ) async {
    final (browser, api) = await open(
      tester,
      const Playback(choices: [original, several], sounds: tracks, height: 1080),
    );
    expect(browser.made.single.url, 'several');
    await tester.tap(find.byKey(const ValueKey('player-options')));
    await tester.pumpAndSettle();
    expect(find.text(strings.playingNow('Medium')), findsOneWidget);
    expect(find.text('1080p'), findsOneWidget, reason: 'its own size is called by its lines');
    browser.made.single.control!.reportSize(small);
    await tester.pumpAndSettle();
    expect(find.text(strings.playingNow('Small')), findsOneWidget, reason: 'the open menu follows');
    await tester.tap(find.byKey(const ValueKey('play-size:720:3000')));
    await tester.pumpAndSettle();
    expect(browser.held, [medium]);

    await tester.tap(find.byKey(const ValueKey('player-options')));
    await tester.pumpAndSettle();
    expect(find.textContaining('Now '), findsNothing, reason: 'a size held is the one picked');
    await tester.tap(find.byKey(const ValueKey('play-automatic')));
    await tester.pumpAndSettle();
    expect(browser.held, [medium, null]);
    expect(browser.made, hasLength(1), reason: 'the same stream all along');
    expect(api.playbackAsks, hasLength(1));

    // Another sound is another stream, of the size held.
    await pick(tester, 'play-size:480:1500');
    await pick(tester, 'play-sound:1');
    expect(api.playbackAsks.last.maxHeight, 480);
    expect(api.playbackAsks.last.maxRateKbps, 1500);
    expect(api.playbackAsks.last.sound, 1);
    await tester.pump(const Duration(seconds: 40));
  });

  test('a player begins with what the link carried last, and a modest size where nothing is known', () {
    const sizes = [small, medium, own];
    expect(startingSize(sizes, null), medium);
    expect(startingSize(sizes, 6000), medium);
    expect(startingSize(sizes, 3000), small);
    expect(startingSize(sizes, 100), small, reason: 'the smallest there is');
    expect(startingSize(sizes, 60000), own);
    expect(startingSize(const [small, medium], null), small, reason: 'never the largest unless the link is known');
    expect(startingSize(const [], 100), isNull);
  });

  testWidgets('an item played as it is gives way to its sizes unless the link carries it', (tester) async {
    const plain = PlaybackChoice(
      how: 'original',
      format: 'x/film; codecs="a,b"',
      url: 'original',
      takes: true,
      rateKbps: 30000,
    );
    const answer = Playback(choices: [plain, several], height: 1080);
    expect((await open(tester, answer)).$1.made.single.url, 'several');
    await tester.pumpWidget(const SizedBox());
    expect((await open(tester, answer, browser: Browser(linkKbps: 80000))).$1.made.single.url, 'original');
    await tester.pumpWidget(const SizedBox());
    const alone = Playback(choices: [plain, sound], height: 1080);
    expect(
      (await open(tester, alone)).$1.made.single.url,
      'original',
      reason: 'without sizes the order is the node\'s',
    );
  });

  testWidgets('with nothing taken the node\'s reason is shown', (tester) async {
    final (browser, _) = await open(tester, const Playback(choices: [original], why: 'this node has no converter'));
    expect(browser.made, isEmpty);
    expect(find.text('this node has no converter'), findsOneWidget);

    // Over words with a button the bars are held: no tap takes them off.
    final back = find.byTooltip(strings.back).hitTestable();
    await tester.tapAt(const Offset(195, 300));
    await tester.pumpAndSettle();
    expect(back, findsOneWidget);
  });

  testWidgets('an item whose codecs nobody knows plays as it is where the browser plays its container', (tester) async {
    const bare = PlaybackChoice(how: 'original', format: 'x/film', url: 'original');
    final (browser, _) = await open(
      tester,
      const Playback(choices: [bare], why: 'its codecs are not known'),
      browser: Browser(playsAll: true),
    );
    expect(browser.made.single.url, 'original');
  });
}

/// Closes the menu by picking what is picked.
Future<void> pick2(WidgetTester tester) async {
  await tester.tap(find.byKey(const ValueKey('play-height:480')));
  await tester.pumpAndSettle();
}
