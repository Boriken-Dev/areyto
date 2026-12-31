import 'dart:async';
import 'dart:ui' as ui;

import 'package:areyto_app/api/api.dart';
import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/api/wire.dart';
import 'package:areyto_app/player/desk.dart';
import 'package:areyto_app/player/player_page.dart';
import 'package:areyto_app/players/settings.dart';
import 'package:areyto_app/players/cues.dart';
import 'package:areyto_app/players/subtitle_overlay.dart';
import 'package:areyto_app/players/subtitle_tracks.dart';
import 'package:areyto_app/players/subtitle_words.dart';
import 'package:areyto_app/strings.dart';
import 'package:areyto_app/targets/registry.dart';
import 'package:areyto_app/targets/system.dart';
import 'package:areyto_app/theme.dart';
import 'package:caney/playback.dart';
import 'package:caney_player/caney_player.dart';
import 'package:caney_player/testing.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/fake_api.dart';
import 'support/player.dart';

const PlaybackChoice film = PlaybackChoice(
  how: 'original',
  format: 'video/x-film',
  url: 'http://node.invalid/film',
  takes: true,
);

/// A player whose place and picture a test sets.
class Screen {
  Screen({this.picture = const Size(1920, 1080), this.starts = true});

  /// The size of the picture it shows.
  final Size picture;

  /// Whether it plays once it is made.
  final bool starts;

  /// Where it stands at this instant, told to the app only by [tell].
  Duration get at => _at;
  Duration _at = Duration.zero;
  set at(Duration value) {
    _at = value;
    if (players.made.isNotEmpty) player.positionNow = value;
  }

  late bool playing = starts;
  final Players players = standInPlayers();

  StandInPlayer get player => players.last;

  /// How often a way was opened.
  int get made => player.told.where((ask) => ask.startsWith('open')).length;

  bool _shown = false;

  /// The player shows its picture, as it does once made.
  void start() {
    _shown = true;
    tell();
  }

  void tell() {
    player.at(at);
    player.shows(film, phase: playing ? PlayerPhase.playing : PlayerPhase.paused, picture: _shown ? picture : null);
  }
}

/// One unit asked for.
class Ask {
  Ask(this.track, this.unit);

  final String track;
  final int unit;
  final Completer<Uint8List> answer = Completer();
  bool cancelled = false;

  @override
  String toString() => '$track/$unit';
}

/// The node's units: each answered as [screens] says, refused as [refusals] says, or held until a test answers it.
class Units {
  final Map<String, List<Map<String, Object?>>> screens = {};
  final Map<String, ApiRefusal> refusals = {};
  final Set<String> held = {};
  final List<Ask> asks = [];

  List<String> get asked => [for (final a in asks) '$a'];

  Future<Uint8List> read(String path, Future<void>? cancel) {
    final query = Uri.parse(path).queryParameters;
    final ask = Ask(query['output']!, int.parse(query['unit']!));
    asks.add(ask);
    unawaited(
      cancel?.then((_) {
        if (ask.answer.isCompleted) return;
        ask.cancelled = true;
        ask.answer.completeError(const ApiRefusal(0, 'aborted'));
      }),
    );
    final key = '$ask';
    if (refusals[key] case final ApiRefusal refusal) {
      ask.answer.completeError(refusal);
    } else if (!held.contains(key)) {
      ask.answer.complete(unitBytes(ask.unit, screens[key] ?? const []));
    }
    return ask.answer.future;
  }
}

Uint8List unitBytes(int n, List<Map<String, Object?>> screens) =>
    dartToWire({'from_ms': n * cueUnitMs, 'to_ms': (n + 1) * cueUnitMs, 'screens': screens});

/// A screen of [lines], each one run of text.
Map<String, Object?> said(int at, List<String> lines, {int? end, bool italic = false}) => {
  'at_ms': at,
  'end_ms': ?end,
  'screen': {
    'lines': [
      for (final line in lines)
        {
          'spans': [
            {'text': line, 'italic': italic},
          ],
        },
    ],
    'pictures': <Object?>[],
  },
};

Map<String, Object?> drawn(int at, Size canvas, Rect place, Uint8List bytes) => {
  'at_ms': at,
  'screen': {
    'canvas': {'width': canvas.width.toInt(), 'height': canvas.height.toInt()},
    'lines': <Object?>[],
    'pictures': [
      {
        'x': place.left.toInt(),
        'y': place.top.toInt(),
        'width': place.width.toInt(),
        'height': place.height.toInt(),
        'forced': false,
        'png': bytes,
      },
    ],
  },
};

OutputOffer offer(
  String key, {
  String? language,
  String? name,
  bool forced = false,
  bool hearing = false,
  bool isDefault = false,
  String? beside,
  String format = cuesFormat,
}) => OutputOffer(
  provider: 'p',
  key: key,
  format: format,
  path: '/api/v1/items/v/content?format=application%2Fvnd.areyto.cues&output=$key&unit=0',
  units: 200,
  beside: beside,
  measures: {
    'language': ?language,
    'name': ?name,
    if (forced) 'forced': true,
    if (hearing) 'hearing_impaired': true,
    if (isDefault) 'default': true,
  },
);

const english = MediaTrack(kind: MediaTrack.sound, language: 'en', isDefault: true);
const french = MediaTrack(kind: MediaTrack.sound, language: 'fre');

class Opened {
  Opened(this.screen, this.api, this.units);

  final Screen screen;
  final FakeApi api;
  final Units units;
}

/// Chapters told by no time: picking one opens the item again in the same player.
const List<Chapter> parts = [
  Chapter(
    title: 'One',
    selector: Selector(kind: Selector.units, value: '0-1'),
  ),
  Chapter(
    title: 'Two',
    selector: Selector(kind: Selector.units, value: '2-3'),
  ),
];

/// The player page open on a film that comes with [offers], in a view of [view], for an account whose record is
/// [record].
Future<Opened> open(
  WidgetTester tester, {
  List<OutputOffer>? offers,
  Units? units,
  Screen? screen,
  Map<String, Object?>? record,
  List<Chapter> chapters = const [],
  List<MediaTrack> sounds = const [english, french],
  Size view = const Size(800, 450),
  Size? coded = const Size(1920, 1080),
}) async {
  tester.view.physicalSize = view;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  final viewers = screen ?? Screen();
  final nodes = units ?? Units();
  final item = fakeItem(
    'v',
    'broad',
    format: 'video/x-film',
    shape: const Shape(temporality: 'recorded', structure: 'stream', stream: StreamShape(durationMs: 6000000)),
  );
  final api = FakeApi(items: [item])
    ..playbacks['v'] = Playback(
      choices: const [film],
      sounds: sounds,
      width: coded?.width.toInt(),
      height: coded?.height.toInt(),
    )
    ..outputLists['v'] = offers ?? [offer('en', language: 'eng'), offer('es', language: 'spa')]
    ..reader = nodes.read;
  if (record != null) api.routes = (_, path, _) async => record;
  await tester.pumpWidget(
    MaterialApp(
      theme: mediaTheme(),
      home: PlayerPage(
        item: item,
        api: api,
        chapters: chapters,
        // The bars stay, unless a test takes them away.
        hideAfter: const Duration(hours: 1),
        registry: TargetRegistry([SystemTarget()]),
      ),
    ),
  );
  await frames(tester);
  viewers.start();
  await frames(tester);
  return Opened(viewers, api, nodes);
}

/// Opens the item again in the same player, coming with [offers] this time.
Future<void> again(WidgetTester tester, Opened opened, {List<OutputOffer>? offers}) async {
  if (offers != null) opened.api.outputLists['v'] = offers;
  await tester.tap(find.byKey(const ValueKey('player-chapters')));
  await frames(tester);
  await tester.tap(find.byKey(const ValueKey('chapter-row:1')));
  await frames(tester);
  opened.screen.tell();
  await frames(tester);
}

/// A few frames: a film that plays with subtitles on never stops asking for the next one.
Future<void> frames(WidgetTester tester) async {
  for (var i = 0; i < 6; i++) {
    await tester.pump(const Duration(milliseconds: 100));
  }
}

/// The film's place moves to [at], as the player would tell it a moment later.
Future<void> go(WidgetTester tester, Screen screen, Duration at) async {
  screen.at = at;
  screen.tell();
  await frames(tester);
}

Finder get button => find.byKey(const ValueKey('player-subtitles'));

Future<void> openList(WidgetTester tester) async {
  await tester.tap(button);
  await frames(tester);
  expect(find.byKey(const ValueKey('subtitles-off')), findsOneWidget);
}

Future<void> choose(WidgetTester tester, String row) async {
  await openList(tester);
  await tester.tap(find.byKey(ValueKey(row)));
  await frames(tester);
}

Finder row(int i) => find.byKey(ValueKey('subtitles-track:$i'));

bool marked(WidgetTester tester, String key) => tester.widget<ListTile>(find.byKey(ValueKey(key))).selected;

/// Whether the keyboard is on the row keyed [key].
bool focused(WidgetTester tester, String key) =>
    Focus.of(tester.element(find.descendant(of: find.byKey(ValueKey(key)), matching: find.byType(Text)).first))
        .hasPrimaryFocus;

PlayerDesk desk(WidgetTester tester) => tester.widget<PlayerDeskScope>(find.byType(PlayerDeskScope)).desk;

/// Whether the player's bars are there to be pressed.
bool barsShown() => find.byKey(const ValueKey('player-play')).hitTestable().evaluate().isNotEmpty;

/// Where the bar at the foot, its fade included, begins: over the padding of its first row, which is the scrubber with no
/// chapter to name.
double barsTop(WidgetTester tester) => tester.getRect(find.byKey(const ValueKey('scrubber'))).top - 4 - fade;

/// How far a bar's ground fades out over the picture past the bar.
const double fade = 48;

String tooltip(WidgetTester tester) => tester.widget<IconButton>(button).tooltip!;

/// Each line is drawn twice, its outline and itself.
void expectLine(String text) => expect(find.text(text), findsNWidgets(2), reason: text);

void expectNoLine(String text) => expect(find.text(text), findsNothing, reason: text);

Future<Uint8List> pictureBytes(WidgetTester tester) async => (await tester.runAsync(() async {
  final recorder = ui.PictureRecorder();
  Canvas(recorder).drawPaint(Paint()..color = const Color(0xFFFF0000));
  final picture = recorder.endRecording();
  final image = await picture.toImage(4, 2);
  final data = await image.toByteData(format: ui.ImageByteFormat.png);
  image.dispose();
  picture.dispose();
  return data!.buffer.asUint8List();
}))!;

/// Lets a picture be decoded, which takes real time, and draws it.
Future<void> decoded(WidgetTester tester) async {
  await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 200)));
  await frames(tester);
}

final picture0 = find.byKey(const ValueKey('subtitles-picture:0'));
final lines = find.byKey(const ValueKey('subtitles-lines'));

void expectRect(Rect actual, Rect wanted) {
  for (final (a, w, side) in [
    (actual.left, wanted.left, 'left'),
    (actual.top, wanted.top, 'top'),
    (actual.width, wanted.width, 'width'),
    (actual.height, wanted.height, 'height'),
  ]) {
    expect(a, moreOrLessEquals(w, epsilon: 0.1), reason: '$side of $actual, wanted $wanted');
  }
}

void main() {
  setUp(() => WidgetController.hitTestWarningShouldBeFatal = true);
  tearDown(() => WidgetController.hitTestWarningShouldBeFatal = false);

  testWidgets('the list is Off and each track by its language, name and marks, those reading alike numbered', (
    tester,
  ) async {
    await open(
      tester,
      offers: [
        offer('a', language: 'eng'),
        offer('b', language: 'eng', forced: true),
        offer('c', language: 'en', hearing: true, beside: 'Film.en.sdh.srt'),
        offer('d', language: 'spa'),
        offer('e', language: 'es'),
        offer('f', name: 'Signs'),
        offer('g'),
        offer('h', language: 'fre', name: 'French forced', forced: true),
        offer('not', format: 'x/else'),
      ],
      sounds: const [],
      view: const Size(800, 1100),
    );
    expect(tooltip(tester), subtitleWords.button('Off'));
    await openList(tester);
    String title(int i) => (tester.widget<ListTile>(row(i)).title! as Text).data!;
    expect(
      [for (var i = 0; i < 8; i++) title(i)],
      [
        'English',
        'English · Forced',
        'English · For the hard of hearing · File beside it',
        'Spanish · 1',
        'Spanish · 2',
        'Signs',
        'Unknown language',
        'French forced',
      ],
    );
    expect(row(8), findsNothing, reason: 'an offer of another format is no track');
    expect(marked(tester, 'subtitles-off'), isTrue);
    await tester.tap(row(3));
    await frames(tester);
    expect(tooltip(tester), subtitleWords.button('Spanish · 1'));
    await openList(tester);
    expect(marked(tester, 'subtitles-off'), isFalse);
    expect(marked(tester, 'subtitles-track:3'), isTrue);
    expect(focused(tester, 'subtitles-track:3'), isTrue);
  });

  testWidgets('no offers, and a node that cannot say, give no button and no error', (tester) async {
    final none = await open(tester, offers: [offer('not', format: 'x/else')]);
    expect(button, findsNothing);
    expect(none.api.asked.where((a) => a == 'outputs v'), hasLength(1));
    await tester.pumpWidget(const SizedBox());

    final old = FakeApi()..refuseOutputs = const ApiRefusal(404, 'no route', code: 'not_found');
    final item = fakeItem(
      'a',
      'broad',
      format: 'video/x-film',
      shape: const Shape(temporality: 'recorded', structure: 'stream'),
    );
    final screen = Screen();
    await tester.pumpWidget(
      MaterialApp(
        home: PlayerPage(item: item, api: old, registry: TargetRegistry([SystemTarget()])),
      ),
    );
    await frames(tester);
    screen.start();
    await frames(tester);
    expect(old.asked, contains('outputs a'));
    expect(button, findsNothing);
    expect(tester.takeException(), isNull);
  });

  testWidgets('they are asked for once, after the film itself, and nothing more while Off', (tester) async {
    final opened = await open(tester, sounds: const []);
    expect(opened.api.asked.indexOf('outputs v'), greaterThan(opened.api.asked.indexOf('playback v')));
    for (final at in [const Duration(seconds: 31), const Duration(minutes: 5), const Duration(seconds: 2)]) {
      await go(tester, opened.screen, at);
    }
    expect(opened.api.asked.where((a) => a == 'outputs v'), hasLength(1));
    expect(opened.units.asks, isEmpty, reason: 'Off asks for no unit');
    expect(tester.binding.transientCallbackCount, 0, reason: 'and follows no frame');
    expect(find.byType(RawImage), findsNothing);
    expect(lines, findsNothing);
  });

  testWidgets('on, another and Off go on the same player, and Off asks nothing', (tester) async {
    final units = Units()
      ..screens['en/0'] = [
        said(1000, ['one']),
      ]
      ..screens['es/0'] = [
        said(1000, ['uno']),
      ];
    final opened = await open(tester, units: units);
    await go(tester, opened.screen, const Duration(seconds: 2));
    final film = tester.element(find.byType(PictureSurface));
    expect(units.asks, isEmpty);

    await choose(tester, 'subtitles-track:0');
    expectLine('one');
    expect(units.asked, ['en/0', 'en/1'], reason: 'the unit now, then the next');
    await choose(tester, 'subtitles-track:1');
    expectLine('uno');
    expectNoLine('one');
    await choose(tester, 'subtitles-off');
    expectNoLine('uno');
    final asked = units.asks.length;
    await go(tester, opened.screen, const Duration(minutes: 3));
    expect(units.asks, hasLength(asked));
    expect(opened.screen.made, 1);
    expect(opened.api.playbackAsks, hasLength(1));
    expect(tester.element(find.byType(PictureSurface)), same(film));
  });

  testWidgets('a screen shows from its time until the next, or until its end, followed each frame', (tester) async {
    final units = Units()
      ..screens['en/0'] = [
        said(1000, ['first'], end: 3000),
        said(5000, ['second']),
        said(8000, []),
        said(9000, ['third'], end: 9500),
      ];
    final opened = await open(tester, units: units);
    await choose(tester, 'subtitles-track:0');
    final screen = opened.screen;

    /// The place moves with nothing told: only a look at each frame finds it.
    Future<void> at(int ms) async {
      screen.at = Duration(milliseconds: ms);
      await tester.pump(const Duration(milliseconds: 16));
    }

    await at(999);
    expectNoLine('first');
    await at(1000);
    expectLine('first');
    await at(2999);
    expectLine('first');
    await at(3000);
    expectNoLine('first');
    await at(5000);
    expectLine('second');
    await at(7999);
    expectLine('second');
    await at(8000);
    expectNoLine('second');
    await at(9000);
    expectLine('third');
    await at(9500);
    expectNoLine('third');

    // Paused, the screen stays, and nothing looks each frame.
    await at(6000);
    screen.playing = false;
    screen.tell();
    await frames(tester);
    await tester.pump(const Duration(seconds: 10));
    expectLine('second');
    expect(tester.binding.transientCallbackCount, 0);
  });

  testWidgets('a jump shows what is held at once, drops what is no longer wanted, and a jump back asks nothing', (
    tester,
  ) async {
    final units = Units()
      ..screens['en/0'] = [
        said(1000, ['start']),
      ]
      ..screens['en/10'] = [
        said(300000, ['later']),
      ]
      ..held.addAll(['en/5', 'en/6']);
    final opened = await open(tester, units: units);
    await choose(tester, 'subtitles-track:0');
    await go(tester, opened.screen, const Duration(seconds: 2));
    expect(units.asked, ['en/0', 'en/1']);

    await go(tester, opened.screen, const Duration(seconds: 150));
    expect(units.asked.last, 'en/5');
    expectNoLine('start');
    final five = units.asks.last;
    expect(five.cancelled, isFalse);

    await go(tester, opened.screen, const Duration(seconds: 301));
    expect(five.cancelled, isTrue, reason: 'no longer wanted');
    expectLine('later');
    expect(units.asked.sublist(units.asked.length - 2), ['en/10', 'en/11']);

    final asked = units.asks.length;
    await go(tester, opened.screen, const Duration(seconds: 2));
    expectLine('start');
    expect(units.asks, hasLength(asked), reason: 'held from before');
  });

  testWidgets('a unit that runs over keeps one screen, and the next unit is there before it is due', (tester) async {
    final straddling = said(29000, ['over'], end: 33000);
    final units = Units()
      ..screens['en/0'] = [straddling]
      ..screens['en/1'] = [straddling];
    final opened = await open(tester, units: units);
    await choose(tester, 'subtitles-track:0');
    await go(tester, opened.screen, const Duration(seconds: 29, milliseconds: 500));
    final before = tester.element(lines);
    await go(tester, opened.screen, const Duration(seconds: 31));
    expectLine('over');
    expect(tester.element(lines), same(before), reason: 'told by both units, it is one screen');
  });

  testWidgets('a unit that fails is left out and tried once more; three in a row are said', (tester) async {
    final units = Units()..refusals['en/0'] = const ApiRefusal(502, 'broke');
    final opened = await open(tester, units: units);
    await choose(tester, 'subtitles-track:0');
    int count(String unit) => units.asked.where((a) => a == unit).length;
    expect(count('en/0'), 1);
    expect(units.asked, ['en/0', 'en/1'], reason: 'the next is still asked for');
    for (var second = 1; second < 20; second += 3) {
      await go(tester, opened.screen, Duration(seconds: second));
    }
    expect(count('en/0'), 1, reason: 'no loop');

    await go(tester, opened.screen, const Duration(seconds: 40));
    await go(tester, opened.screen, const Duration(seconds: 5));
    expect(count('en/0'), 2, reason: 'once more when come to again');
    await go(tester, opened.screen, const Duration(seconds: 40));
    await go(tester, opened.screen, const Duration(seconds: 5));
    expect(count('en/0'), 2);
    await openList(tester);
    expect(find.byKey(const ValueKey('subtitles-unreadable')), findsNothing, reason: 'one unit, however often');
    await tester.tapAt(const Offset(400, 5));
    await frames(tester);

    units.refusals['en/4'] = const ApiRefusal(502, 'broke');
    units.refusals['en/5'] = const ApiRefusal(406, 'none');
    units.refusals['en/6'] = const ApiRefusal(502, 'broke');
    // Unit 4 fails as the next of 3 and again when due; then 5; then 6.
    await go(tester, opened.screen, const Duration(seconds: 100));
    await go(tester, opened.screen, const Duration(seconds: 130));
    await openList(tester);
    expect(find.text(subtitleWords.unreadable), findsNothing, reason: 'two since one was read');
    await tester.tapAt(const Offset(400, 5));
    await frames(tester);
    await go(tester, opened.screen, const Duration(seconds: 160));
    await openList(tester);
    expect(find.text(subtitleWords.unreadable), findsOneWidget);
    await tester.tapAt(const Offset(400, 5));
    await frames(tester);
    await go(tester, opened.screen, const Duration(seconds: 300));
    await openList(tester);
    expect(find.text(subtitleWords.unreadable), findsNothing, reason: 'one was read again');
  });

  testWidgets('a busy node is asked again after what it says, and not for what is left behind', (tester) async {
    final units = Units()
      ..refusals['en/0'] = const ApiRefusal(503, 'busy', retryAfter: Duration(seconds: 7))
      ..screens['en/0'] = [
        said(1000, ['there']),
      ];
    final opened = await open(tester, units: units);
    opened.screen.at = const Duration(seconds: 2);
    await choose(tester, 'subtitles-track:0');
    expect(units.asked, ['en/0'], reason: 'the next waits for the one due now');
    await tester.pump(const Duration(seconds: 5));
    expect(units.asks, hasLength(1));
    units.refusals.remove('en/0');
    await tester.pump(const Duration(seconds: 2));
    await frames(tester);
    expect(units.asked, ['en/0', 'en/0', 'en/1']);
    expectLine('there');

    units.refusals['en/5'] = const ApiRefusal(503, 'busy', retryAfter: Duration(seconds: 2));
    await go(tester, opened.screen, const Duration(seconds: 150));
    await go(tester, opened.screen, const Duration(seconds: 300));
    final asked = units.asks.length;
    await tester.pump(const Duration(seconds: 30));
    expect(units.asks, hasLength(asked), reason: 'the wait went with the jump');
  });

  test('what was chosen takes the same marks first, then the default, then the first of the language', () {
    SubtitleTrack of(OutputOffer o) => SubtitleTrack.of(o);
    final tracks = [
      of(offer('full', language: 'eng')),
      of(offer('forced', language: 'eng', forced: true)),
      of(offer('deaf', language: 'eng', hearing: true, isDefault: true)),
      of(offer('es', language: 'spa')),
    ];
    String? take(SubtitleChoice c, [List<SubtitleTrack>? of]) => c.among(of ?? tracks)?.id;
    expect(take(const SubtitleChoice(language: 'en')), 'p:full');
    expect(take(const SubtitleChoice(language: 'en', forced: true)), 'p:forced');
    expect(take(const SubtitleChoice(language: 'eng', hearing: true)), 'p:deaf');
    expect(take(const SubtitleChoice(language: 'eng', forced: true, hearing: true)), 'p:deaf', reason: 'the default');
    expect(take(const SubtitleChoice(language: 'eng'), tracks.sublist(1, 2)), 'p:forced', reason: 'the first there is');
    expect(take(const SubtitleChoice(language: 'fr')), isNull);
    expect(take(SubtitleChoice.of(tracks[2])), 'p:deaf');
  });

  test('what an account asks for shows: never, only for another language, or always', () {
    final tracks = [
      for (final o in [
        offer('en', language: 'eng'),
        offer('es', language: 'spa'),
        offer('fr-forced', language: 'fra', forced: true),
      ])
        SubtitleTrack.of(o),
    ];
    String? show(SubtitlesShown when, {String? read, String? heard, String? sound}) =>
        startingTrack(tracks, sound, PlayPreferences(subtitles: read, sound: heard, show: when))?.id;
    expect(show(SubtitlesShown.never, read: 'es', sound: 'fre'), isNull);
    expect(show(SubtitlesShown.other, read: 'es', sound: 'en'), 'p:es');
    expect(
      show(SubtitlesShown.other, read: 'es', sound: 'spa'),
      isNull,
      reason: 'the language they read',
    );
    expect(
      show(SubtitlesShown.other, read: 'de', sound: 'fre'),
      'p:fr-forced',
      reason: 'none of theirs: the forced',
    );
    expect(
      show(SubtitlesShown.other, heard: 'es', sound: 'en'),
      'p:es',
      reason: 'by the sound they prefer',
    );
    expect(show(SubtitlesShown.other, read: 'es'), isNull, reason: 'the sound does not say its language');
    expect(show(SubtitlesShown.other, sound: 'fre'), 'p:fr-forced', reason: 'nothing set');
    expect(show(SubtitlesShown.always, read: 'es', sound: 'spa'), 'p:es');
    expect(
      show(SubtitlesShown.always, read: 'de', sound: 'en'),
      isNull,
      reason: 'not in another one instead',
    );
    expect(show(SubtitlesShown.always, sound: 'en'), 'p:en');
  });

  testWidgets('the account\'s subtitle language is what an item starts with', (tester) async {
    final opened = await open(
      tester,
      record: {
        'subtitles': {'language': 'es', 'show': 'always'},
      },
    );
    expect(tooltip(tester), subtitleWords.button('Spanish'));
    expect(opened.units.asked, ['es/0', 'es/1']);
  });

  testWidgets('what was chosen goes on while the player is open, by language, and not past it', (tester) async {
    final opened = await open(tester, chapters: parts);
    await choose(tester, 'subtitles-track:1');
    await again(
      tester,
      opened,
      offers: [
        offer('es2', language: 'es'),
        offer('en', language: 'eng'),
      ],
    );
    expect(tooltip(tester), subtitleWords.button('Spanish'));
    expect(opened.units.asked, contains('es2/0'));

    await choose(tester, 'subtitles-off');
    await again(tester, opened, offers: [offer('en-forced', language: 'eng', forced: true)]);
    expect(tooltip(tester), subtitleWords.button('Off'), reason: 'off too, forced ones and all');
    await tester.pumpWidget(const SizedBox());

    await open(tester);
    expect(tooltip(tester), subtitleWords.button('Off'), reason: 'a player opened again starts from the account');
    await tester.pumpWidget(const SizedBox());
    await open(tester, offers: [offer('en-forced', language: 'eng', forced: true)]);
    expect(tooltip(tester), subtitleWords.button('English · Forced'));
  });

  testWidgets('a forced track of the sound\'s language shows by itself, until Off is chosen for the film', (
    tester,
  ) async {
    final offers = [
      offer('en', language: 'eng'),
      offer('en-forced', language: 'eng', forced: true),
      offer('fr-forced', language: 'fra', forced: true),
    ];
    final units = Units()
      ..screens['en-forced/0'] = [
        said(0, ['sign']),
      ];
    await open(tester, offers: offers, units: units);
    expectLine('sign');
    await openList(tester);
    expect(marked(tester, 'subtitles-track:1'), isTrue);
    expect(marked(tester, 'subtitles-off'), isFalse);
    await tester.tapAt(const Offset(400, 5));
    await frames(tester);

    // Another sound, another forced track.
    desk(tester).options = const PlayOptions(picked: PlayPick(sound: 1), onPick: _nothing, sounds: [english, french]);
    await frames(tester);
    expect(units.asked, contains('fr-forced/0'));
    expect(tooltip(tester), subtitleWords.button('French · Forced'));

    await choose(tester, 'subtitles-off');
    expectNoLine('sign');
    desk(tester).options = const PlayOptions(picked: PlayPick(), onPick: _nothing, sounds: [english, french]);
    await frames(tester);
    expect(tooltip(tester), subtitleWords.button('Off'), reason: 'off for this film, whatever the sound');
    await tester.pumpWidget(const SizedBox());

    await open(tester, offers: offers, units: units);
    expectLine('sign');
  });

  testWidgets('a forced track of another language does not show by itself, nor one where the sound\'s is unknown', (
    tester,
  ) async {
    final offers = [offer('fr-forced', language: 'fra', forced: true)];
    final opened = await open(tester, offers: offers);
    expect(tooltip(tester), subtitleWords.button('Off'));
    expect(opened.units.asks, isEmpty);
    await tester.pumpWidget(const SizedBox());
    final unsaid = await open(
      tester,
      offers: offers,
      sounds: const [MediaTrack(kind: MediaTrack.sound)],
    );
    expect(unsaid.units.asks, isEmpty);
  });

  testWidgets('c turns them off, and on again as last chosen', (tester) async {
    final opened = await open(tester, sounds: const [], chapters: parts);
    Future<void> c() async {
      await tester.sendKeyEvent(LogicalKeyboardKey.keyC);
      await frames(tester);
    }

    await choose(tester, 'subtitles-track:1');
    await c();
    expect(tooltip(tester), subtitleWords.button('Off'));
    await c();
    expect(tooltip(tester), subtitleWords.button('Spanish'));
    await c();

    // Off in what the player opens next too; c brings the last chosen.
    await again(tester, opened);
    expect(tooltip(tester), subtitleWords.button('Off'));
    await c();
    expect(tooltip(tester), subtitleWords.button('Spanish'));
    await tester.pumpWidget(const SizedBox());

    // With nothing chosen in this player it takes the default track.
    final two = [offer('a', language: 'eng'), offer('b', language: 'spa', isDefault: true)];
    await open(tester, offers: two, sounds: const []);
    await c();
    expect(tooltip(tester), subtitleWords.button('Spanish'));
    await tester.pumpWidget(const SizedBox());

    // With a language preferred, that one.
    await open(
      tester,
      offers: [
        offer('a', language: 'eng', isDefault: true),
        offer('b', language: 'spa'),
      ],
      sounds: const [],
      record: {
        'subtitles': {'language': 'es'},
      },
    );
    await c();
    expect(tooltip(tester), subtitleWords.button('Spanish'));
  });

  testWidgets('c works with the keyboard on the picture, on a button and in a list', (tester) async {
    await open(tester, sounds: const []);
    Future<void> c() async {
      await tester.sendKeyEvent(LogicalKeyboardKey.keyC);
      await frames(tester);
    }

    await c();
    expect(tooltip(tester), subtitleWords.button('English'), reason: 'on the picture');

    // OK brings the keyboard to the bar, to play.
    await tester.sendKeyEvent(LogicalKeyboardKey.enter);
    await frames(tester);
    expect(
      Focus.of(tester.element(find.byIcon(Icons.pause_rounded))).hasPrimaryFocus,
      isTrue,
      reason: 'the keyboard is on a button',
    );
    await c();
    expect(tooltip(tester), subtitleWords.button('Off'));

    await openList(tester);
    expect(focused(tester, 'subtitles-off'), isTrue);
    await c();
    expect(tooltip(tester), subtitleWords.button('English'));
    expect(marked(tester, 'subtitles-track:0'), isTrue, reason: 'the open list follows');
  });

  testWidgets('c gives back a forced track that showed by itself, which still follows the sound', (tester) async {
    final offers = [
      offer('en-forced', language: 'eng', forced: true),
      offer('fr-forced', language: 'fra', forced: true),
    ];
    await open(tester, offers: offers);
    await tester.sendKeyEvent(LogicalKeyboardKey.keyC);
    await frames(tester);
    expect(tooltip(tester), subtitleWords.button('Off'));
    await tester.sendKeyEvent(LogicalKeyboardKey.keyC);
    await frames(tester);
    expect(tooltip(tester), subtitleWords.button('English · Forced'));
    desk(tester).options = const PlayOptions(picked: PlayPick(sound: 1), onPick: _nothing, sounds: [english, french]);
    await frames(tester);
    expect(tooltip(tester), subtitleWords.button('French · Forced'));
  });

  test('a picture lies on the film\'s own picture, by the canvas\'s lines', () {
    const space = Size(1000, 1000);
    Rect on(Size shown, Size canvas, Size? coded) => canvasRect(pictureRect(shown, space), canvas, coded: coded);

    const hd = Size(1920, 1080);
    expectRect(pictureRect(hd, space), const Rect.fromLTWH(0, 218.75, 1000, 562.5));
    expectRect(on(hd, hd, hd), const Rect.fromLTWH(0, 218.75, 1000, 562.5));
    // Its black bars cut away: the canvas is higher than the picture and lies over it by its middle.
    expectRect(pictureRect(const Size(1920, 800), space), const Rect.fromLTWH(0, 291.667, 1000, 416.667));
    expectRect(on(const Size(1920, 800), hd, const Size(1920, 800)), const Rect.fromLTWH(0, 218.75, 1000, 562.5));
    // A DVD's 720 by 480 shown at 16:9: its lines are the coded ones.
    const dvd = Size(720, 480);
    expectRect(on(const Size(854, 480), dvd, dvd), const Rect.fromLTWH(0, 218.97, 1000, 562.06));
    // As many lines and another width: a disc's narrow pixels, or a DVD made anew with square ones.
    expectRect(on(hd, hd, const Size(1440, 1080)), const Rect.fromLTWH(0, 218.75, 1000, 562.5));
    expectRect(on(const Size(854, 480), dvd, const Size(854, 480)), const Rect.fromLTWH(0, 218.97, 1000, 562.06));
    // A DVD's bars cut away: with its own narrow pixels, and made anew with square ones, wide and not.
    expectRect(on(const Size(854, 360), dvd, const Size(720, 360)), const Rect.fromLTWH(0, 218.97, 1000, 562.06));
    expectRect(on(const Size(720, 304), dvd, const Size(720, 304)), const Rect.fromLTWH(0, 218.75, 1000, 562.5));
    expectRect(on(const Size(640, 448), dvd, const Size(640, 448)), const Rect.fromLTWH(0, 125, 1000, 750));
    // Shown smaller than coded, the places are the same.
    expectRect(on(const Size(1280, 720), hd, hd), const Rect.fromLTWH(0, 218.75, 1000, 562.5));
    // Within 2% is stretched to the picture.
    expectRect(on(hd, const Size(1920, 1090), hd), const Rect.fromLTWH(0, 218.75, 1000, 562.5));
    // A canvas half as wide as the coded picture: each of its lines is two coded ones.
    expectRect(on(hd, const Size(960, 540), hd), const Rect.fromLTWH(0, 218.75, 1000, 562.5));

    // With no coded size: a DVD's shape is taken for the picture's height, another for square pixels.
    for (final canvas in [dvd, const Size(720, 576), const Size(640, 480)]) {
      expectRect(on(const Size(854, 480), canvas, null), const Rect.fromLTWH(0, 218.97, 1000, 562.06));
    }
    expectRect(on(const Size(1920, 800), hd, null), const Rect.fromLTWH(0, 218.75, 1000, 562.5));
    // A DVD with its black bars cut away: only the coded size tells that the canvas is higher.
    expectRect(on(const Size(854, 360), dvd, const Size(720, 360)), const Rect.fromLTWH(0, 218.97, 1000, 562.06));
  });

  test('what falls outside is moved in whole, the low ones together', () {
    const space = Size(1000, 500);
    final moved = movedInside(const [
      Rect.fromLTWH(-20, -10, 100, 50),
      Rect.fromLTWH(950, 420, 100, 40),
      Rect.fromLTWH(100, 480, 100, 40),
    ], space);
    expectRect(moved[0], const Rect.fromLTWH(0, 0, 100, 50));
    expectRect(moved[1], const Rect.fromLTWH(900, 400, 100, 40));
    expectRect(moved[2], const Rect.fromLTWH(100, 460, 100, 40));
  });

  for (final (name, shown, coded, canvas, place, wanted) in [
    (
      'a film of 16:9 with a canvas of 1920 by 1080',
      const Size(1920, 1080),
      const Size(1920, 1080),
      const Size(1920, 1080),
      const Rect.fromLTWH(480, 900, 960, 120),
      const Rect.fromLTWH(250, 687.5, 500, 62.5),
    ),
    (
      'one of 1920 by 800 with that canvas',
      const Size(1920, 800),
      const Size(1920, 800),
      const Size(1920, 1080),
      const Rect.fromLTWH(480, 900, 960, 120),
      const Rect.fromLTWH(250, 687.5, 500, 62.5),
    ),
    (
      'a DVD\'s 720 by 480 shown at 16:9',
      const Size(854, 480),
      const Size(720, 480),
      const Size(720, 480),
      const Rect.fromLTWH(180, 400, 360, 40),
      const Rect.fromLTWH(250, 687.35, 500, 46.84),
    ),
    (
      // Only the coded size tells that this canvas is higher than the picture.
      'a DVD\'s film with its bars cut away',
      const Size(854, 360),
      const Size(720, 360),
      const Size(720, 480),
      const Rect.fromLTWH(180, 400, 360, 40),
      const Rect.fromLTWH(250, 687.35, 500, 46.84),
    ),
  ]) {
    testWidgets('a picture is drawn where it belongs: $name', (tester) async {
      final bytes = await pictureBytes(tester);
      final units = Units()..screens['en/0'] = [drawn(0, canvas, place, bytes)];
      await open(
        tester,
        units: units,
        screen: Screen(picture: shown),
        coded: coded,
        view: const Size(1000, 1000),
      );
      await choose(tester, 'subtitles-track:0');
      await decoded(tester);
      expectRect(tester.getRect(picture0), wanted);
      expect(tester.widget<RawImage>(picture0).filterQuality, FilterQuality.medium);
    });
  }

  testWidgets('a picture is moved up over the bars, freed with its screen, and never takes a tap', (tester) async {
    final bytes = await pictureBytes(tester);
    const hd = Size(1920, 1080);
    final units = Units()
      ..screens['en/0'] = [drawn(0, hd, const Rect.fromLTWH(480, 960, 960, 120), bytes), said(20000, [])];
    final opened = await open(tester, units: units);
    await choose(tester, 'subtitles-track:0');
    await decoded(tester);
    expect(tester.getRect(picture0).bottom, moreOrLessEquals(barsTop(tester), epsilon: 0.1));
    await tester.tapAt(const Offset(400, 200));
    await frames(tester);
    expect(barsShown(), isFalse);
    expect(tester.getRect(picture0).bottom, moreOrLessEquals(450, epsilon: 0.1));
    // A tap on the picture is the film's.
    await tester.tapAt(tester.getCenter(picture0));
    await frames(tester);
    expect(barsShown(), isTrue);

    final image = tester.widget<RawImage>(picture0).image!;
    expect(image.debugDisposed, isFalse);
    await go(tester, opened.screen, const Duration(seconds: 21));
    expect(picture0, findsNothing);
    expect(image.debugDisposed, isTrue);
  });

  testWidgets('lines stand at the picture\'s foot, above the bars while they show', (tester) async {
    final units = Units()
      ..screens['en/0'] = [
        said(0, ['one', 'two']),
      ];
    final semantics = tester.ensureSemantics();
    await open(tester, units: units);
    await choose(tester, 'subtitles-track:0');
    expect(tester.getRect(lines).bottom, moreOrLessEquals(barsTop(tester), epsilon: 0.1));
    expect(tester.getRect(lines).width, moreOrLessEquals(720, epsilon: 0.1), reason: '90% of the picture');
    expect(tester.getCenter(lines).dx, moreOrLessEquals(400, epsilon: 0.1));
    await tester.tapAt(const Offset(400, 100));
    await frames(tester);
    expect(tester.getRect(lines).bottom, moreOrLessEquals(427.5, epsilon: 0.1), reason: 'the bars are gone');
    final text = tester.widget<Text>(find.text('one').last);
    expect(text.style!.fontSize, 22.5, reason: 'a twentieth of the picture');
    expect(text.style!.color, Colors.white);
    expect(tester.widget<Text>(find.text('one').first).style!.foreground!.style, PaintingStyle.stroke);
    expect(find.bySemanticsLabel(RegExp('one|two')), findsNothing, reason: 'not read by itself');
    expect(find.bySemanticsLabel(RegExp('Choose subtitles')), findsNothing, reason: 'the bars are hidden');
    semantics.dispose();
  });

  testWidgets('what is drawn high on the picture stands under the bar at the top, and goes back with it', (
    tester,
  ) async {
    final bytes = await pictureBytes(tester);
    const hd = Size(1920, 1080);
    final units = Units()..screens['en/0'] = [drawn(0, hd, const Rect.fromLTWH(480, 0, 960, 120), bytes)];
    await open(tester, units: units);
    await choose(tester, 'subtitles-track:0');
    await decoded(tester);
    final top = tester.getRect(find.byTooltip(strings.back)).bottom + 4 + fade;
    expect(tester.getRect(picture0).top, moreOrLessEquals(top, epsilon: 0.1));
    await tester.tapAt(const Offset(400, 200));
    await frames(tester);
    expect(tester.getRect(picture0).top, moreOrLessEquals(0, epsilon: 0.1));
  });

  testWidgets('a list from the foot of a phone moves the captions up, one at the side of a wide window does not', (
    tester,
  ) async {
    final units = Units()
      ..screens['en/0'] = [
        said(0, ['one']),
      ];
    await open(tester, units: units, view: const Size(390, 500));
    await choose(tester, 'subtitles-track:0');
    final before = tester.getRect(lines).bottom;
    await openList(tester);
    final list = tester.getRect(find.byKey(const ValueKey('subtitles-off'))).top;
    expect(before, greaterThan(list), reason: 'the list lies over where they stood');
    expect(tester.getRect(lines).bottom, lessThan(list));
    await tester.tapAt(const Offset(195, 40));
    await frames(tester);
    expect(tester.getRect(lines).bottom, moreOrLessEquals(before, epsilon: 0.1));

    await tester.pumpWidget(const SizedBox());
    await open(tester, units: units);
    await choose(tester, 'subtitles-track:0');
    final wide = tester.getRect(lines);
    await openList(tester);
    expect(tester.getRect(lines), wide);
  });

  testWidgets('a small picture still has lines of 16, italics as said, broken to fit', (tester) async {
    final long = List.filled(20, 'word').join(' ');
    final units = Units()
      ..screens['en/0'] = [
        said(0, [long, 'שלום, עולם.'], italic: true),
      ];
    await open(tester, units: units, view: const Size(390, 844));
    await choose(tester, 'subtitles-track:0');
    final text = tester.widget<Text>(find.text(long).last);
    expect(text.style!.fontSize, 16);
    final span = (text.textSpan! as TextSpan).children!.single as TextSpan;
    expect(span.style!.fontStyle, FontStyle.italic);
    expect(tester.getSize(find.text(long).last).height, greaterThan(30), reason: 'on more than one line');
    expect(tester.getRect(lines).width, moreOrLessEquals(351, epsilon: 0.1));
    expect(text.textDirection, TextDirection.ltr);
    expect(tester.widget<Text>(find.text('שלום, עולם.').last).textDirection, TextDirection.rtl);
  });

  testWidgets('a closed player leaves nothing behind: no request, timer, frame or picture', (tester) async {
    final units = Units()..held.add('en/0');
    await open(tester, units: units);
    await choose(tester, 'subtitles-track:0');
    expect(units.asks.single.cancelled, isFalse);
    await tester.pumpWidget(const SizedBox());
    await frames(tester);
    expect(units.asks.single.cancelled, isTrue);
    expect(tester.binding.transientCallbackCount, 0);

    // A wait for a busy node goes too: a timer left would fail the test.
    final busy = Units()..refusals['en/0'] = const ApiRefusal(503, 'busy', retryAfter: Duration(minutes: 1));
    await open(tester, units: busy);
    await choose(tester, 'subtitles-track:0');
    await tester.pumpWidget(const SizedBox());
    await frames(tester);
    expect(busy.asks, hasLength(1));
  });

  testWidgets('a key the browser does not repeat: one press of c is one turn', (tester) async {
    await open(tester, sounds: const []);
    await tester.sendKeyDownEvent(LogicalKeyboardKey.keyC);
    await tester.sendKeyRepeatEvent(LogicalKeyboardKey.keyC);
    await tester.sendKeyUpEvent(LogicalKeyboardKey.keyC);
    await frames(tester);
    expect(tooltip(tester), subtitleWords.button('English'));
  });
}

void _nothing(PlayPick _) {}
