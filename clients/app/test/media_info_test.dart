import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/sections/item.dart';
import 'package:areyto_app/targets/picture.dart';
import 'package:areyto_app/targets/registry.dart';
import 'package:areyto_app/theme.dart';
import 'package:areyto_app/views/media_info.dart';
import 'package:flutter/services.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/fake_api.dart';

const Size phone = Size(390, 844);
const Size wide = Size(1280, 900);

const Shape stream = Shape(temporality: 'recorded', structure: 'stream', stream: StreamShape(durationMs: 6000000));
const Shape pages = Shape(temporality: 'static', structure: 'sequence');
const Shape still = Shape(temporality: 'static', structure: 'single');

/// Each item as the node answers its page's `media`: the item's shape, what the page shows and what it must say.
final Map<String, (Shape, Map<String, Object?>)> answers = {
  'film': (
    stream,
    {
      'file': {
        'library': 'films',
        'name': 'Big Film (2001).mkv',
        'folder': 'films/Big Film (2001)',
        'format': 'video/x-matroska',
        'format_name': 'MKV',
        'size': 4200000000,
        'modified': '2026-11-02T10:00:00Z',
        'bit_rate': 5600000,
      },
      'video': [
        {
          'codec': 'h264',
          'codec_name': 'H.264',
          'width': 1920,
          'height': 1080,
          'resolution': '1080p',
          'profile': 'High',
          'level': '4.1',
          'frame_rate': 23.976,
          'bit_depth': 8,
          'default': true,
        },
      ],
      'audio': [
        {
          'language': 'eng',
          'codec': 'dts',
          'codec_name': 'DTS',
          'channels': 8,
          'layout': '7.1',
          'sample_rate': 48000,
          'default': true,
        },
        {'language': 'spa', 'codec': 'aac', 'codec_name': 'AAC', 'channels': 2, 'layout': 'Stereo'},
      ],
      'subtitles': [
        {'language': 'spa', 'codec': 'subrip', 'codec_name': 'SRT', 'forced': true},
      ],
      'badges': ['1080p', 'H.264', 'DTS 7.1'],
    },
  ),
  'episode': (
    stream,
    {
      'file': {'library': 'shows', 'name': 'Show S01E02.mp4', 'format_name': 'MP4', 'size': 350000000},
      'video': [
        {'codec_name': 'HEVC', 'width': 1280, 'height': 720, 'resolution': '720p', 'hdr': 'HDR10', 'bit_depth': 10},
      ],
      'audio': [
        {'language': 'jpn', 'codec_name': 'AAC', 'layout': 'Stereo', 'default': true},
      ],
      'subtitles': [
        {'language': 'eng', 'codec_name': 'ASS', 'default': true},
        {'language': 'spa', 'codec_name': 'SRT', 'external': true},
      ],
      'badges': ['720p', 'HEVC', 'HDR10', 'AAC Stereo'],
    },
  ),
  'song': (
    stream,
    {
      'file': {'library': 'music', 'name': '01 Song.flac', 'format_name': 'FLAC', 'size': 32000000},
      'audio': [
        {'codec_name': 'FLAC', 'layout': 'Stereo', 'sample_rate': 96000, 'bit_depth': 24},
      ],
      'badges': ['FLAC Stereo', '24-bit 96 kHz'],
    },
  ),
  'issue': (
    pages,
    {
      'file': {'library': 'comics', 'name': 'Issue 1.cbz', 'format_name': 'CBZ', 'size': 48000000},
      'pages': 24,
      'badges': ['CBZ', '24 pages'],
    },
  ),
  'shot': (
    still,
    {
      'file': {'library': 'pictures', 'name': 'IMG_0001.jpg', 'format_name': 'JPEG', 'size': 3400000},
      'width': 4032,
      'height': 3024,
      'badges': ['JPEG', '4032 × 3024'],
    },
  ),
};

/// What each one's Media info must say, beyond its badges.
final Map<String, List<String>> lines = {
  'film': [
    'films/Big Film (2001)',
    '4.20 GB',
    '5.6 Mb/s',
    'H.264 · 1920 × 1080 (1080p) · High@4.1 · 23.976 fps · 8-bit · Default',
    'English · DTS · 7.1 · 48 kHz · Default',
    'Spanish · AAC · Stereo',
    'Spanish · SRT · Forced',
  ],
  'episode': [
    'Show S01E02.mp4',
    'HEVC · 1280 × 720 (720p) · 10-bit · HDR10',
    'Japanese · AAC · Stereo · Default',
    'English · ASS · Default',
    'Spanish · SRT · External',
  ],
  'song': ['01 Song.flac', 'FLAC · Stereo · 96 kHz · 24-bit'],
  'issue': ['Issue 1.cbz', 'CBZ', '24'],
  'shot': ['IMG_0001.jpg', 'JPEG', '4032 × 3024'],
};

Future<void> show(WidgetTester tester, String id, Size size) async {
  tester.view.physicalSize = size;
  tester.view.devicePixelRatio = 1;
  addTearDown(tester.view.reset);
  final (shape, media) = answers[id]!;
  final item = fakeItem(id, 'broad', title: 'Item $id', shape: shape);
  final api = FakeApi(items: [item]);
  api.mediaAnswers[id] = media;
  await tester.pumpWidget(
    MaterialApp(
      theme: mediaTheme(),
      home: ItemPage(item: item, api: api, registry: TargetRegistry(const [PictureTarget()]), catalog: fakeCatalog),
    ),
  );
  await tester.pumpAndSettle();
}

Finder get page => find.descendant(of: find.byType(CustomScrollView), matching: find.byType(Scrollable)).first;

Future<void> reachMedia(WidgetTester tester) async {
  await tester.scrollUntilVisible(find.byKey(const ValueKey('item-media')), 300, scrollable: page);
  await tester.pumpAndSettle();
}

void main() {
  testWidgets('an instant is shown as people read it, and text that is none as it is', (tester) async {
    late BuildContext at;
    await tester.pumpWidget(
      MaterialApp(
        home: Builder(
          builder: (context) {
            at = context;
            return const SizedBox();
          },
        ),
      ),
    );
    final noon = DateTime(2026, 11, 2, 12).toUtc().toIso8601String();
    expect(instantShown(at, noon), 'Nov 2, 2026 12:00 PM');
    expect(instantShown(at, 'some day'), 'some day');
  });

  for (final id in answers.keys) {
    for (final (name, size) in [('a phone', phone), ('a wide screen', wide)]) {
      testWidgets('$id: badges under the title and Media info, on $name', (tester) async {
        final semantics = tester.ensureSemantics();
        await show(tester, id, size);
        final badges = answers[id]!.$2['badges']! as List<String>;
        expect(find.byKey(const ValueKey('item-badges')), findsOneWidget);
        for (final b in badges) {
          expect(
            find.descendant(of: find.byKey(const ValueKey('item-badges')), matching: find.text(b)),
            findsOneWidget,
          );
        }
        expect(find.bySemanticsLabel('Media: ${badges.join(', ')}'), findsOneWidget);
        await reachMedia(tester);
        for (final line in lines[id]!) {
          expect(
            find.descendant(of: find.byKey(const ValueKey('item-media')), matching: find.text(line)),
            findsOneWidget,
            reason: '$id says $line',
          );
        }
        expect(find.bySemanticsLabel(RegExp(r'^Source\. ')), findsOneWidget);
        expect(tester.takeException(), isNull);
        semantics.dispose();
      });
    }
  }

  testWidgets('on a wide screen the groups stand side by side, on a phone one under another', (tester) async {
    Offset at(String key) => tester.getTopLeft(find.byKey(ValueKey(key)));
    await show(tester, 'film', wide);
    await reachMedia(tester);
    expect(at('media-video').dy, at('media-source').dy);
    expect(at('media-video').dx, greaterThan(at('media-source').dx));
    await show(tester, 'film', phone);
    await reachMedia(tester);
    await tester.scrollUntilVisible(find.byKey(const ValueKey('media-video')), 200, scrollable: page);
    expect(at('media-video').dx, at('media-source').dx);
    expect(at('media-video').dy, greaterThan(at('media-source').dy));
  });

  testWidgets('a screen reader hears each group whole, a track a line', (tester) async {
    final semantics = tester.ensureSemantics();
    await show(tester, 'film', wide);
    await reachMedia(tester);
    expect(
      find.bySemanticsLabel('Audio. 1: English · DTS · 7.1 · 48 kHz · Default. 2: Spanish · AAC · Stereo'),
      findsOneWidget,
    );
    expect(find.bySemanticsLabel(RegExp(r'^Video\. H\.264 · 1920 × 1080')), findsOneWidget);
    semantics.dispose();
  });

  testWidgets('the keyboard reaches each group', (tester) async {
    await show(tester, 'film', wide);
    await reachMedia(tester);
    bool inside(String key) {
      final focus = FocusManager.instance.primaryFocus?.context;
      if (focus == null) return false;
      return find
          .descendant(of: find.byKey(ValueKey(key)), matching: find.byWidget(focus.widget), matchRoot: true)
          .evaluate()
          .isNotEmpty;
    }

    final reached = <String>{};
    for (var i = 0; i < 60 && reached.length < 4; i++) {
      await tester.sendKeyEvent(LogicalKeyboardKey.tab);
      await tester.pump();
      for (final key in ['media-source', 'media-video', 'media-audio', 'media-subtitles']) {
        if (inside(key)) reached.add(key);
      }
    }
    expect(reached, {'media-source', 'media-video', 'media-audio', 'media-subtitles'});
  });

  test('sizes and rates read as people say them', () {
    expect(bytesShown(512), '512 B');
    expect(bytesShown(4200000000), '4.20 GB');
    expect(bytesShown(48000000), '48.0 MB');
    expect(bitRateShown(320000), '320 kb/s');
    expect(bitRateShown(5600000), '5.6 Mb/s');
  });

  test('a page with no media answer shows no part', () {
    expect(MediaInfo.of(null).isEmpty, isTrue);
    expect(ItemDetail.of({'item': <String, Object?>{}}).media.badges, isEmpty);
  });
}
