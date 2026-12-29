import 'dart:typed_data';
import 'dart:ui' show Size;

import '../api/models.dart';
import '../api/wire.dart';

/// The media type of a unit of subtitles: a map in guatiao's wire encoding.
const String cuesFormat = 'application/vnd.areyto.cues';

/// How long a unit is: unit `n` is for the time from `n` of these up to the next.
const int cueUnitMs = 30000;

/// A run of text that reads one way.
class CueSpan {
  const CueSpan(this.text, {this.italic = false});

  final String text;
  final bool italic;
}

/// A picture of a screen: where it lies on the canvas, and its bytes.
class CuePicture {
  const CuePicture({required this.x, required this.y, required this.width, required this.height, required this.png});

  final double x;
  final double y;
  final double width;
  final double height;
  final Uint8List png;
}

/// What shows from [atMs] until [endMs], or until the next screen: lines of text, pictures, or nothing.
class CueScreen {
  const CueScreen({required this.atMs, this.endMs, this.lines = const [], this.pictures = const [], this.canvas});

  factory CueScreen.of(Object? value) {
    final f = Fields.of(value);
    final screen = f.maybe('screen') ?? const Fields({});
    final canvas = screen.maybe('canvas');
    final width = canvas?.number('width') ?? 0, height = canvas?.number('height') ?? 0;
    return CueScreen(
      atMs: f.integer('at_ms'),
      endMs: f.maybeInteger('end_ms'),
      lines: screen
          .list('lines', (line) {
            return Fields.of(line)
                .list('spans', (span) {
                  final s = Fields.of(span);
                  return CueSpan(s.text('text'), italic: s.flag('italic'));
                })
                .where((s) => s.text.isNotEmpty)
                .toList();
          })
          .where((line) => line.isNotEmpty)
          .toList(),
      pictures: screen
          .list('pictures', (picture) {
            final p = Fields.of(picture);
            final png = p.map['png'];
            return CuePicture(
              x: p.number('x'),
              y: p.number('y'),
              width: p.number('width'),
              height: p.number('height'),
              png: png is Uint8List ? png : Uint8List(0),
            );
          })
          .where((p) => p.width > 0 && p.height > 0 && p.png.isNotEmpty)
          .toList(),
      canvas: width > 0 && height > 0 ? Size(width, height) : null,
    );
  }

  final int atMs;
  final int? endMs;
  final List<List<CueSpan>> lines;
  final List<CuePicture> pictures;

  /// What the pictures' places are of.
  final Size? canvas;

  bool get blank => lines.isEmpty && (pictures.isEmpty || canvas == null);
}

/// One unit: its screens in the order they begin.
class CueUnit {
  const CueUnit(this.screens);

  /// The unit [bytes] hold, or null when they hold none.
  static CueUnit? read(Uint8List bytes) {
    try {
      final map = wireToDart(bytes);
      if (map is! Map || map['screens'] is! List) return null;
      return CueUnit(Fields.of(map).list('screens', CueScreen.of));
    } on Exception {
      return null;
    } on Error {
      // Bytes cut short or of another shape end in a range or type error.
      return null;
    }
  }

  final List<CueScreen> screens;

  /// What shows at [at]: the last screen begun by then whose end has not passed; null when nothing does.
  CueScreen? at(Duration at) {
    final ms = at.inMilliseconds;
    CueScreen? found;
    for (final screen in screens) {
      if (screen.atMs <= ms) found = screen;
    }
    if (found == null || found.blank) return null;
    final end = found.endMs;
    return end != null && ms >= end ? null : found;
  }
}
