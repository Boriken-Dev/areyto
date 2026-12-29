import 'dart:async';
import 'dart:math' show max, min;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';

import 'cues.dart';

/// A screen of one track: the same screen, told by two units, is one.
@immutable
class ShownScreen {
  const ShownScreen(this.track, this.screen);

  final String track;
  final CueScreen screen;

  @override
  bool operator ==(Object other) => other is ShownScreen && other.track == track && other.screen.atMs == screen.atMs;

  @override
  int get hashCode => Object.hash(track, screen.atMs);
}

/// The player's picture: the size it is shown at, and the size it is coded in, each when known.
typedef PictureShape = ({Size? shown, Size? coded});

/// Where a picture of [shown]'s shape lies when it is shown whole in [space].
Rect pictureRect(Size shown, Size space) {
  final scale = min(space.width / shown.width, space.height / shown.height);
  final width = shown.width * scale, height = shown.height * scale;
  return Rect.fromLTWH((space.width - width) / 2, (space.height - height) / 2, width, height);
}

/// Whether a picture shown in [shown]'s shape and coded at [coded] has square pixels.
bool _square(Size shown, Size coded) => (shown.aspectRatio / coded.aspectRatio - 1).abs() <= 0.02;

/// Where [canvas] lies over the picture at [picture]: as wide as it, and as high as its lines come to. [coded] is the
/// size the picture is coded in, when known.
Rect canvasRect(Rect picture, Size canvas, {Size? coded}) {
  double height;
  final disc = canvas.width == 720 && (canvas.height == 480 || canvas.height == 576);
  if (canvas.height == coded?.height) {
    // As many lines: the same picture, made wider or narrower.
    height = picture.height;
  } else if (coded != null && disc && _square(picture.size, coded)) {
    // A disc's canvas was shown at 16:9 or 4:3. The picture was made anew from it with square pixels, so its coded
    // size no longer tells which: a wide one comes from the wide shape.
    height = picture.width / (picture.width / picture.height > 1.5 ? 16 / 9 : 4 / 3);
  } else if (coded != null) {
    // A line of the canvas is a coded line where both are as wide, else in the same proportion.
    height = canvas.height * (coded.width / canvas.width) * picture.height / coded.height;
  } else {
    final shape = canvas.width / canvas.height;
    final whole = [4 / 3, 3 / 2, 5 / 4, picture.width / picture.height].any((s) => (shape / s - 1).abs() <= 0.02);
    height = whole ? picture.height : canvas.height * picture.width / canvas.width;
  }
  if ((height - picture.height).abs() <= picture.height * 0.02) height = picture.height;
  return Rect.fromCenter(center: picture.center, width: picture.width, height: height);
}

/// [rects] moved, each whole, into [space]. Those in its lower half that reach past its foot move up together, so that
/// they keep their places among themselves.
List<Rect> movedInside(List<Rect> rects, Size space) {
  bool low(Rect r) => r.center.dy > space.height / 2;
  final up = [for (final r in rects.where(low)) r.bottom - space.height].fold(0.0, max);
  return [
    for (final r in rects.map((r) => low(r) ? r.translate(0, -up) : r))
      Rect.fromLTWH(
        r.left.clamp(0.0, max(0.0, space.width - r.width)),
        r.top.clamp(0.0, max(0.0, space.height - r.height)),
        r.width,
        r.height,
      ),
  ];
}

/// The subtitles over the picture, in the space the picture is shown in. A screen reader does not read them by itself.
class SubtitleOverlay extends StatelessWidget {
  const SubtitleOverlay({super.key, required this.screen, required this.shape, required this.covered});

  final ValueListenable<ShownScreen?> screen;
  final ValueListenable<PictureShape> shape;

  /// How far the player's bars, or a list, reach into the space from its top and its foot.
  final ValueListenable<EdgeInsets> covered;

  @override
  Widget build(BuildContext context) => ExcludeSemantics(
    child: ValueListenableBuilder(
      valueListenable: screen,
      builder: (context, shown, _) => shown == null
          ? const SizedBox.shrink()
          : _Screen(key: ValueKey(shown), screen: shown.screen, shape: shape, covered: covered),
    ),
  );
}

/// One screen: its pictures decoded once, and freed when it goes.
class _Screen extends StatefulWidget {
  const _Screen({super.key, required this.screen, required this.shape, required this.covered});

  final CueScreen screen;
  final ValueListenable<PictureShape> shape;
  final ValueListenable<EdgeInsets> covered;

  @override
  State<_Screen> createState() => _ScreenState();
}

class _ScreenState extends State<_Screen> {
  late final List<ui.Image?> _images = List.filled(widget.screen.pictures.length, null);

  @override
  void initState() {
    super.initState();
    for (final (i, picture) in widget.screen.pictures.indexed) {
      unawaited(_decode(i, picture.png));
    }
  }

  Future<void> _decode(int i, Uint8List png) async {
    final ui.Image image;
    try {
      final codec = await ui.instantiateImageCodec(png);
      image = (await codec.getNextFrame()).image;
      codec.dispose();
    } on Exception {
      // Bytes that are no picture show nothing.
      return;
    }
    if (!mounted) return image.dispose();
    setState(() => _images[i] = image);
  }

  @override
  void dispose() {
    for (final image in _images) {
      image?.dispose();
    }
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: Listenable.merge([widget.shape, widget.covered]),
    builder: (context, _) => LayoutBuilder(builder: _laid),
  );

  Widget _laid(BuildContext context, BoxConstraints box) {
    final screen = widget.screen, shape = widget.shape.value, canvas = screen.canvas;
    final space = box.biggest;
    final shown = shape.shown ?? shape.coded ?? canvas ?? space;
    final picture = pictureRect(shown, space);
    // What is left between the bars.
    final covered = widget.covered.value;
    final free = Size(space.width, max(0.0, space.height - covered.top - covered.bottom));
    var places = const <Rect>[];
    if (canvas != null) {
      final over = canvasRect(picture, canvas, coded: shape.coded);
      final sx = over.width / canvas.width, sy = over.height / canvas.height;
      places = [
        for (final place in movedInside([
          for (final p in screen.pictures)
            Rect.fromLTWH(over.left + p.x * sx, over.top + p.y * sy - covered.top, p.width * sx, p.height * sy),
        ], free))
          place.translate(0, covered.top),
      ];
    }
    final width = picture.width * 0.9;
    final foot = min(picture.bottom - picture.height * 0.05, space.height - covered.bottom);
    return Stack(
      children: [
        for (final (i, place) in places.indexed)
          if (_images[i] case final ui.Image image)
            Positioned.fromRect(
              rect: place,
              child: RawImage(
                key: ValueKey('subtitles-picture:$i'),
                image: image,
                fit: BoxFit.fill,
                filterQuality: FilterQuality.medium,
              ),
            ),
        if (screen.lines.isNotEmpty)
          Positioned(
            left: picture.center.dx - width / 2,
            width: width,
            bottom: space.height - foot,
            child: Column(
              key: const ValueKey('subtitles-lines'),
              mainAxisSize: MainAxisSize.min,
              crossAxisAlignment: CrossAxisAlignment.stretch,
              children: [for (final line in screen.lines) _Line(line, size: max(16, picture.height / 20))],
            ),
          ),
      ],
    );
  }
}

/// The first letter of [text] is of a script written from the right.
bool _fromRight(String text) {
  final first = RegExp(r'\p{L}', unicode: true).firstMatch(text)?.group(0)?.runes.first;
  if (first == null) return false;
  return (first >= 0x0590 && first <= 0x08FF) ||
      (first >= 0xFB1D && first <= 0xFDFF) ||
      (first >= 0xFE70 && first <= 0xFEFF);
}

/// A line of text, white with a dark outline.
class _Line extends StatelessWidget {
  const _Line(this.spans, {required this.size});

  final List<CueSpan> spans;
  final double size;

  @override
  Widget build(BuildContext context) {
    final outline = Paint()
      ..style = PaintingStyle.stroke
      ..strokeWidth = size * 0.18
      ..strokeJoin = StrokeJoin.round
      ..color = const Color(0xE6000000);
    final direction = _fromRight(spans.map((s) => s.text).join()) ? TextDirection.rtl : TextDirection.ltr;
    Widget text({Color? color, Paint? foreground}) => Text.rich(
      TextSpan(
        children: [
          for (final s in spans)
            TextSpan(
              text: s.text,
              style: TextStyle(fontStyle: s.italic ? FontStyle.italic : FontStyle.normal),
            ),
        ],
      ),
      textAlign: TextAlign.center,
      textDirection: direction,
      textScaler: TextScaler.noScaling,
      style: TextStyle(
        fontSize: size,
        height: 1.25,
        letterSpacing: 0,
        fontWeight: FontWeight.w500,
        decoration: TextDecoration.none,
        color: color,
        foreground: foreground,
      ),
    );
    return Stack(
      fit: StackFit.passthrough,
      children: [
        text(foreground: outline),
        text(color: const Color(0xFFFFFFFF)),
      ],
    );
  }
}
