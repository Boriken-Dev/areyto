import 'dart:async';
import 'dart:ui' as ui;

import 'package:areyto_app/api/api.dart';
import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/strings.dart';
import 'package:areyto_app/targets/picture.dart';
import 'package:areyto_app/theme.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/fake_api.dart';

Finder key(String name) => find.byKey(ValueKey(name));

/// A picture file of [width] by [height].
Future<Uint8List> file(WidgetTester tester, int width, int height) async {
  final bytes = await tester.runAsync(() async {
    final recorder = ui.PictureRecorder();
    Canvas(recorder).drawColor(const Color(0xff336699), BlendMode.src);
    final image = await recorder.endRecording().toImage(width, height);
    return image.toByteData(format: ui.ImageByteFormat.png);
  });
  return bytes!.buffer.asUint8List();
}

/// The addresses the pictures were asked at, in order.
List<String> reads(FakeApi api) => [
  for (final call in api.asked)
    if (call.startsWith('read ')) call.split('/content').last,
];

/// Lets what was asked for come, and be decoded and drawn.
Future<void> come(WidgetTester tester) async {
  for (var i = 0; i < 3; i++) {
    await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 30)));
    await tester.pump();
  }
}

Future<void> zoom(WidgetTester tester, double scale) async {
  final viewer = tester.widget<InteractiveViewer>(find.byType(InteractiveViewer));
  viewer.transformationController!.value = Matrix4.diagonal3Values(scale, scale, 1);
  await tester.pump(const Duration(milliseconds: 300));
}

/// Has the small picture of the item in the cache at [edge], as a list that showed it leaves it.
Future<ui.Image> listed(WidgetTester tester, int edge) async {
  final image = (await tester.runAsync(() async {
    final recorder = ui.PictureRecorder();
    Canvas(recorder).drawColor(const Color(0xff996633), BlendMode.src);
    return recorder.endRecording().toImage(edge, edge * 3 ~/ 4);
  }))!;
  final api = FakeApi();
  imageCache.putIfAbsent(
    NetworkImage(api.artworkUrl('p', 'thumb', edge: edge), headers: api.headers),
    () => OneFrameImageStreamCompleter(SynchronousFuture(ImageInfo(image: image))),
  );
  addTearDown(() {
    imageCache
      ..clear()
      ..clearLiveImages();
  });
  return image;
}

String shownSmall(WidgetTester tester) =>
    (tester.widget<Image>(key('still-small')).image as NetworkImage).url.split('/').last;

typedef Reader = Future<Uint8List> Function(String path, Future<void>? cancel);

Future<FakeApi> show(
  WidgetTester tester,
  Reader reader, {
  String? format = 'image/jpeg',
  double ratio = 1,
  List<String> art = const ['thumb'],
  ApiRefusal? Function(String call)? refuse,
}) async {
  tester.view.physicalSize = Size(800 * ratio, 600 * ratio);
  tester.view.devicePixelRatio = ratio;
  addTearDown(tester.view.reset);
  final item = Item(
    ref: 'p',
    id: 'p',
    contentType: 'any',
    itemKind: 'any',
    shape: const Shape(temporality: 'static', structure: 'single'),
    title: 'p',
    format: format,
    art: art,
  );
  final api = FakeApi(items: [item])
    ..reader = reader
    ..refuse = refuse;
  await tester.pumpWidget(
    MaterialApp(
      theme: mediaTheme(),
      home: Material(
        child: StillPicture(item: item, api: api),
      ),
    ),
  );
  await tester.pump();
  return api;
}

Future<Uint8List> never(String path, Future<void>? cancel) => Completer<Uint8List>().future;

void main() {
  testWidgets('a picture is asked at the screen\'s size in whole steps, and waited for', (tester) async {
    final api = await show(tester, never);
    expect(reads(api), ['?limit.max_edge=1024']);
    expect(key('still-waiting'), findsOneWidget, reason: 'never a black page');
    await tester.pumpWidget(const SizedBox());

    expect(reads(await show(tester, never, ratio: 3)), ['?limit.max_edge=2560']);
  });

  for (final (platform, most) in [(TargetPlatform.android, 4096), (TargetPlatform.linux, 8192)]) {
    testWidgets('no more is asked than graphics draw on ${platform.name}', (tester) async {
      debugDefaultTargetPlatformOverride = platform;
      final api = await show(tester, never, ratio: 20);
      debugDefaultTargetPlatformOverride = null;
      expect(reads(api), ['?limit.max_edge=$most']);
    });
  }

  testWidgets('a file that may move is asked for whole', (tester) async {
    final api = await show(tester, never, format: 'image/gif');
    expect(reads(api), ['']);
    await zoom(tester, 8);
    expect(reads(api), hasLength(1));
  });

  testWidgets('zoomed into, the next larger one is asked for, and the one shown stays until it comes', (tester) async {
    final first = await file(tester, 1024, 768);
    final larger = Completer<Uint8List>();
    final api = await show(tester, (path, _) async => path.endsWith('=1024') ? first : larger.future);
    await come(tester);
    expect(key('still-screen'), findsOneWidget);
    await zoom(tester, 1.1);
    expect(reads(api), hasLength(1), reason: 'its own pixels are enough');
    await zoom(tester, 2);
    expect(reads(api), ['?limit.max_edge=1024', '?limit.max_edge=2048']);
    expect(key('still-screen'), findsOneWidget);
    expect(key('still-waiting'), findsNothing);
    final before = tester.widget<Image>(key('still-screen')).image;
    larger.complete(await file(tester, 1500, 1125));
    await come(tester);
    expect(tester.widget<Image>(key('still-screen')).image, isNot(before));
    await zoom(tester, 8);
    expect(reads(api), hasLength(2), reason: 'it came at its own size: there is no larger one');
  });

  testWidgets('a larger one that does not come leaves the one shown, and is asked for again by the next zoom', (
    tester,
  ) async {
    final first = await file(tester, 1024, 768);
    final api = await show(
      tester,
      (path, _) async => path.endsWith('=1024') ? first : throw const ApiRefusal(0, 'no link'),
    );
    await come(tester);
    await zoom(tester, 2);
    await come(tester);
    expect(key('still-screen'), findsOneWidget);
    expect(key('still-failed'), findsNothing);
    expect(reads(api), hasLength(2));
    await zoom(tester, 2.1);
    expect(reads(api), hasLength(3));
  });

  testWidgets('one the node has nothing drawn of says which kind it is and why, and offers the file', (tester) async {
    var asked = false;
    await show(
      tester,
      (_, _) async => throw const ApiRefusal(406, 'nothing fits', why: ['No converter is installed.']),
      format: 'image/x-sony-arw',
      refuse: (call) {
        if (call != 'ticket p') return null;
        asked = true;
        return const ApiRefusal(500, 'no ticket');
      },
    );
    await come(tester);
    expect(key('still-not-drawn'), findsOneWidget);
    expect(find.textContaining('SONY ARW'), findsOneWidget);
    expect(find.text('No converter is installed.'), findsOneWidget);
    expect(key('still-retry'), findsNothing, reason: 'the same would come again');
    expect(key('still-not-given'), findsNothing);
    // A ticket refused: a link that opened would leave the test.
    await tester.tap(key('still-download'));
    await come(tester);
    expect(asked, isTrue);
    expect(key('still-not-given'), findsOneWidget);
  });

  testWidgets('a file that does not decode here is one that is not drawn', (tester) async {
    await show(tester, (_, _) async => Uint8List.fromList([1, 2, 3, 4]), format: null);
    await come(tester);
    expect(key('still-not-drawn'), findsOneWidget);
    expect(find.text(strings.pictureNotDrawn(null)), findsOneWidget);
    expect(key('still-retry'), findsNothing);
  });

  testWidgets('a node not reached, or busy, is asked again by the button', (tester) async {
    final picture = await file(tester, 400, 300);
    for (final status in [0, 503]) {
      var there = false;
      final api = await show(tester, (_, _) async => there ? picture : throw ApiRefusal(status, 'not now'));
      await come(tester);
      expect(key('still-failed'), findsOneWidget);
      expect(key('still-download'), findsNothing);
      there = true;
      await tester.tap(key('still-retry'));
      await tester.pump();
      expect(key('still-waiting'), findsOneWidget);
      await come(tester);
      expect(key('still-screen'), findsOneWidget);
      expect(tester.widget<Image>(key('still-screen')).fit, BoxFit.scaleDown, reason: 'a small one keeps its size');
      expect(reads(api), hasLength(2));
      await tester.pumpWidget(const SizedBox());
      imageCache
        ..clear()
        ..clearLiveImages();
    }
  });

  testWidgets('the small picture a list has stands in the same place until the first one comes', (tester) async {
    await listed(tester, 256);
    final picture = Completer<Uint8List>();
    await show(tester, (_, _) => picture.future);
    expect(shownSmall(tester), 'thumb?edge=256', reason: 'the size already read, not another');
    expect(tester.widget<Image>(key('still-small')).fit, BoxFit.contain);
    expect(key('still-coming'), findsOneWidget);
    expect(key('still-waiting'), findsNothing);
    final place = tester.getRect(key('still-small'));
    picture.complete(await file(tester, 1024, 768));
    await come(tester);
    expect(tester.getRect(key('still-screen')), place);
    expect(tester.widget<Image>(key('still-screen')).fit, BoxFit.contain);
    expect(key('still-small'), findsNothing);
    expect(key('still-coming'), findsNothing);
  });

  testWidgets('the small picture stays under the words when the picture cannot be had', (tester) async {
    for (final (status, said) in [(406, 'still-not-drawn'), (503, 'still-failed')]) {
      await listed(tester, 512);
      await show(tester, (_, _) async => throw ApiRefusal(status, 'not given'));
      await come(tester);
      expect(shownSmall(tester), 'thumb?edge=512');
      expect(key(said), findsOneWidget);
      expect(key('still-coming'), findsNothing, reason: 'nothing is on its way');
      await tester.pumpWidget(const SizedBox());
    }
  });

  testWidgets('with no small picture, or one that may move, the page waits without one', (tester) async {
    await listed(tester, 512);
    for (final (art, format) in [
      (const <String>[], 'image/jpeg'),
      (const ['thumb'], 'image/gif'),
    ]) {
      await show(tester, never, art: art, format: format);
      expect(key('still-small'), findsNothing);
      expect(key('still-coming'), findsNothing);
      expect(key('still-waiting'), findsOneWidget);
      await tester.pumpWidget(const SizedBox());
    }
  });

  testWidgets('leaving the page ends what it was still reading', (tester) async {
    var ended = false;
    await show(tester, (_, cancel) {
      cancel!.then((_) => ended = true);
      return Completer<Uint8List>().future;
    });
    await tester.pumpWidget(const SizedBox());
    await tester.pump();
    expect(ended, isTrue);
  });
}
