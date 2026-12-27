import 'dart:async';
import 'dart:io';

import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/targets/picture.dart';
import 'package:areyto_app/theme.dart';
import 'package:flutter_test/flutter_test.dart';
import 'package:material_ui/material_ui.dart';

import 'support/fake_api.dart';

/// A link so slow that nothing comes.
class SlowClient extends Fake implements HttpClient {
  @override
  set autoUncompress(bool on) {}

  @override
  Future<HttpClientRequest> getUrl(Uri url) => Completer<HttpClientRequest>().future;
}

/// Runs [body] over a [SlowClient].
Future<void> slowly(Future<void> Function() body) async {
  debugNetworkImageHttpClientProvider = SlowClient.new;
  try {
    await body();
  } finally {
    debugNetworkImageHttpClientProvider = null;
  }
}

Finder get screen => find.byKey(const ValueKey('still-screen'));
Finder get file => find.byKey(const ValueKey('still-image:0'));

Future<FakeApi> show(
  WidgetTester tester, {
  List<String> art = const ['thumb'],
  String format = 'image/jpeg',
  double ratio = 1,
}) async {
  tester.view.physicalSize = Size(800 * ratio, 600 * ratio);
  tester.view.devicePixelRatio = ratio;
  // One still waited for in another test is not waited for here.
  imageCache
    ..clear()
    ..clearLiveImages();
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
  final api = FakeApi(items: [item]);
  await tester.pumpWidget(
    MaterialApp(
      theme: mediaTheme(),
      home: TicketedPicture(item: item, api: api),
    ),
  );
  await tester.pump();
  return api;
}

void main() {
  testWidgets(
    'the node\'s picture is shown at the screen\'s size, and the file is read once it is zoomed into',
    (tester) => slowly(() async {
      await show(tester);
      final image = tester.widget<Image>(screen).image as NetworkImage;
      expect(image.url, endsWith('/artwork/thumb?edge=1024'));
      expect(find.byKey(const ValueKey('still-waiting')), findsOneWidget, reason: 'never a black page');
      expect(file, findsNothing);

      final viewer = tester.widget<InteractiveViewer>(find.byType(InteractiveViewer));
      viewer.transformationController!.value = Matrix4.diagonal3Values(2, 2, 1);
      await tester.pump();
      await tester.pump();
      expect(file, findsOneWidget);
      final whole = tester.widget<Image>(file).image as ResizeImage;
      expect((whole.width, whole.height, whole.policy), (4096, 4096, ResizeImagePolicy.fit));
      expect(screen, findsOneWidget, reason: 'the node\'s picture stays under it');
    }),
  );

  testWidgets(
    'the file is read at once where the node has no picture, may show too little, or the picture moves',
    (tester) => slowly(() async {
      await show(tester, art: const []);
      expect(screen, findsNothing);
      expect(file, findsOneWidget);
      await tester.pumpWidget(const SizedBox());
      await show(tester, ratio: 3);
      expect(file, findsOneWidget, reason: '2400 pixels wide, past the node\'s largest');
      await tester.pumpWidget(const SizedBox());
      await show(tester, format: 'image/gif');
      expect(file, findsOneWidget);
    }),
  );

  testWidgets('a picture of the node\'s that does not load gives way to the file, and that one says it failed', (
    tester,
  ) async {
    // Every address is refused in a test.
    await show(tester);
    await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 200)));
    await tester.pump();
    await tester.pump();
    expect(screen, findsNothing);
    await tester.runAsync(() => Future<void>.delayed(const Duration(milliseconds: 200)));
    await tester.pump();
    await tester.pump();
    expect(find.byKey(const ValueKey('still-retry')), findsOneWidget);
  });
}
