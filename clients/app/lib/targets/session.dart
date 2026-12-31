import 'dart:async';
import 'dart:math' as math;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../player/progress.dart';
import '../player/reader.dart';
import '../strings.dart';
import '../views/failed.dart';
import 'records.dart';
import 'target.dart';

/// The most pixels the node renders a page at (its `api::MOST_PIXELS`, 4096 × 4096).
const int nodeMostPixels = 4096 * 4096;

String _words(Object error) => error is ApiRefusal ? failureWords(error) : strings.didNotLoad;

/// [bgrx] pixels (blue, green, red, a byte unused) as RGBA, opaque.
Uint8List bgrxToRgba(Uint8List bgrx) {
  final rgba = Uint8List(bgrx.length - bgrx.length % 4);
  for (var i = 0; i < rgba.length; i += 4) {
    rgba
      ..[i] = bgrx[i + 2]
      ..[i + 1] = bgrx[i + 1]
      ..[i + 2] = bgrx[i]
      ..[i + 3] = 255;
  }
  return rgba;
}

/// The width and height to ask a page at for a box of [size] device pixels: whole pixels, at most [most] of them,
/// keeping the box's shape. `(0, 0)` for a box with no area.
(int, int) pagePixelsFor(Size size, {int most = nodeMostPixels}) {
  if (!size.isFinite || size.isEmpty) return (0, 0);
  final scale = math.min(1.0, math.sqrt(most / (size.width * size.height)));
  final w = math.max(1, (size.width * scale).round());
  final h = math.max(1, (size.height * scale).round());
  // Rounding up may pass the bound by a row.
  return w * h > most ? (w, most ~/ w) : (w, h);
}

/// [page]'s pixels as an image. Throws [FormatException] for pixels that are not `bgrx` or not as many as its size.
Future<ui.Image> pageImage(PagePixels page) {
  final size = page.width * page.height * 4;
  if (page.format != 'bgrx' || size == 0 || page.pixels.length < size) {
    throw FormatException('a ${page.width} by ${page.height} page in ${page.format}, ${page.pixels.length} bytes');
  }
  final done = Completer<ui.Image>();
  ui.decodeImageFromPixels(
    bgrxToRgba(Uint8List.sublistView(page.pixels, 0, size)),
    page.width,
    page.height,
    ui.PixelFormat.rgba8888,
    done.complete,
  );
  return done.future;
}

/// A `records` session's rows, read a page at a time: the first at once, each next when the table reaches the end of
/// what is read. A page shorter than asked is the end so far; a live session's is asked again after [every].
class SessionRows extends RowSource {
  SessionRows({
    required this.api,
    required this.session,
    this.live = false,
    this.page = 100,
    this.every = const Duration(seconds: 1),
  }) {
    _more();
  }

  final AreytoApi api;
  final String session;
  final bool live;

  /// How many rows are asked at once; the node answers at most 100.
  final int page;

  /// How long a live session waits after a short page before asking again.
  final Duration every;

  final List<Map<String, Object?>> _kept = [];
  final List<String> _columns = [];
  bool _end = false;
  bool _asking = false;
  bool _gone = false;
  Timer? _again;

  /// Every key the rows read so far have, in the order first seen.
  @override
  List<String> get columns => _columns;

  @override
  int get count => _kept.length;

  @override
  Future<List<List<Object?>>> rows(int offset, int count) async => [
    for (var i = offset; i < math.min(offset + count, _kept.length); i++) [for (final c in _columns) _kept[i][c]],
  ];

  @override
  void reachedEnd() => _more();

  Future<void> _more() async {
    if (_asking || _gone || _end) return;
    _asking = true;
    final List<Map<String, Object?>> got;
    try {
      got = await api.rows(session, offset: _kept.length, count: page);
    } on ApiRefusal {
      // A session that ended or was refused gives no more rows.
      _end = true;
      return;
    } finally {
      _asking = false;
    }
    if (_gone) return;
    for (final row in got) {
      _kept.add(row);
      for (final key in row.keys) {
        if (!_columns.contains(key)) _columns.add(key);
      }
    }
    if (got.length < page) {
      _end = true;
      if (live) {
        _again = Timer(every, () {
          _end = false;
          _more();
        });
      }
    }
    if (got.isNotEmpty) notifyListeners();
  }

  @override
  void dispose() {
    _gone = true;
    _again?.cancel();
    super.dispose();
  }
}

/// One unit of a `pages` session, rendered by the node at [width] by [height] pixels and decoded as any picture is.
@immutable
class SessionPageImage extends ImageProvider<SessionPageImage> {
  const SessionPageImage({
    required this.api,
    required this.session,
    required this.unit,
    required this.width,
    required this.height,
  });

  final AreytoApi api;
  final String session;
  final int unit;
  final int width;
  final int height;

  @override
  Future<SessionPageImage> obtainKey(ImageConfiguration configuration) => SynchronousFuture(this);

  @override
  ImageStreamCompleter loadImage(SessionPageImage key, ImageDecoderCallback decode) =>
      OneFrameImageStreamCompleter(_load());

  Future<ImageInfo> _load() async => ImageInfo(
    image: await pageImage(await api.page(session, unit, width: width, height: height)),
  );

  @override
  bool operator ==(Object other) =>
      other is SessionPageImage &&
      identical(other.api, api) &&
      other.session == session &&
      other.unit == unit &&
      other.width == width &&
      other.height == height;

  @override
  int get hashCode => Object.hash(identityHashCode(api), session, unit, width, height);
}

/// A `pages` session's units, each asked of the node at the size it is drawn in, in device pixels.
class SessionPages implements PageSource {
  const SessionPages({required this.api, required this.session});

  final AreytoApi api;
  final String session;

  @override
  Widget page(BuildContext context, int index) => LayoutBuilder(
    builder: (context, box) {
      final (w, h) = pagePixelsFor(box.biggest * MediaQuery.devicePixelRatioOf(context));
      if (w == 0 || h == 0) return const SizedBox();
      return Image(
        image: SessionPageImage(api: api, session: session, unit: index, width: w, height: h),
        fit: BoxFit.contain,
        gaplessPlayback: true,
        errorBuilder: (_, e, _) => Center(child: Text(_words(e))),
      );
    },
  );
}

/// What a `render` target of the node's draws for [item]: the output it names, else `pages` for a sequence and
/// `records` for a stream; `null` for anything else, which the app does not draw from a session.
String? sessionOutput(Offer offer, Item item) {
  if (offer.mode != 'render') return null;
  final named = offer.output;
  if (named != null) return named == 'records' || named == 'pages' ? named : null;
  if (item.shape.sequence != null) return 'pages';
  if (item.shape.structure == 'stream') return 'records';
  return null;
}

/// A `render` target that runs on the node: the app opens a session of it and draws the session's rows or pages.
class SessionTarget implements RenderTarget {
  const SessionTarget(this.offer, this.output, {this.every = const Duration(seconds: 1)});

  final Offer offer;

  @override
  final String output;

  /// How long a live session's rows wait after a short page before asking again.
  final Duration every;

  @override
  String get id => offer.target;

  @override
  Fit fit(Item item) => offer.fit;

  /// Equal for the same target, destination and output, so a choice of it outlives the offers being asked again.
  @override
  bool operator ==(Object other) =>
      other is SessionTarget &&
      other.offer.target == offer.target &&
      other.offer.destination.id == offer.destination.id &&
      other.output == output;

  @override
  int get hashCode => Object.hash(offer.target, offer.destination.id, output);

  @override
  Widget open(BuildContext context, Item item, AreytoApi api, {ProgressKeeper? progress}) => SessionView(
    key: ValueKey('session:${offer.target}:${offer.destination.id}'),
    target: this,
    item: item,
    api: api,
    progress: progress,
  );
}

/// A session of a [SessionTarget]'s, started when shown and stopped when closed.
class SessionView extends StatefulWidget {
  const SessionView({super.key, required this.target, required this.item, required this.api, this.progress});

  final SessionTarget target;
  final Item item;
  final AreytoApi api;

  /// Told the unit a reader shows.
  final ProgressKeeper? progress;

  @override
  State<SessionView> createState() => _SessionViewState();
}

class _SessionViewState extends State<SessionView> {
  String? _session;
  SessionRows? _rows;
  Object? _error;

  @override
  void initState() {
    super.initState();
    final offer = widget.target.offer;
    widget.api
        .play(widget.item.ref, target: offer.target, destination: offer.destination.id)
        .then(
          (id) {
            if (!mounted) {
              widget.api.stop(id).catchError((Object _) {});
              return;
            }
            setState(() {
              _session = id;
              if (widget.target.output == 'records') {
                _rows = SessionRows(
                  api: widget.api,
                  session: id,
                  live: widget.item.shape.live,
                  every: widget.target.every,
                );
              }
            });
          },
          onError: (Object e) {
            if (mounted) setState(() => _error = e);
          },
        );
  }

  @override
  void dispose() {
    _rows?.dispose();
    final session = _session;
    if (session != null) widget.api.stop(session).catchError((Object _) {});
    super.dispose();
  }

  @override
  Widget build(BuildContext context) {
    final session = _session;
    if (_error != null) return Center(child: Text(_words(_error!)));
    if (session == null) return Center(child: Text(strings.loading));
    final rows = _rows;
    if (rows != null) return RecordsView(source: rows, live: widget.item.shape.live);
    final shape = widget.item.shape.sequence;
    if (shape == null) return Center(child: Text(strings.noTarget));
    return PageReader(
      shape: shape,
      pages: SessionPages(api: widget.api, session: session),
      initial: widget.item.state?.unit ?? shape.start,
      onTurn: widget.progress?.unit,
    );
  }
}
