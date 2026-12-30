import 'dart:async';
import 'dart:math' show max, min;

import 'package:caney/window_files.dart' show openLinkWhen;
import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../player/progress.dart';
import '../player/still.dart';
import '../players/still_formats.dart';
import '../strings.dart';
import '../views/artwork.dart';
import 'node_picture.dart';
import 'target.dart';

/// Whether [item] is one still picture: what [PictureTarget] draws, and what a set of them is stepped through as.
bool showsStill(Item item) =>
    item.shape.structure == 'single' && (item.format ?? '').toLowerCase().startsWith('image/');

/// The next and previous stills of the set the one shown was opened from, for the still view's buttons.
class StillSetScope extends InheritedWidget {
  const StillSetScope({super.key, this.onNext, this.onPrevious, required super.child});

  final VoidCallback? onNext;
  final VoidCallback? onPrevious;

  static StillSetScope? maybeOf(BuildContext context) => context.dependOnInheritedWidgetOfExactType<StillSetScope>();

  @override
  bool updateShouldNotify(StillSetScope old) => old.onNext != onNext || old.onPrevious != onPrevious;
}

/// A still picture (output `image`), decoded by the platform from what the node gives of it.
class PictureTarget implements RenderTarget {
  const PictureTarget();

  @override
  String get id => 'picture';

  @override
  String get output => 'image';

  @override
  Fit fit(Item item) => showsStill(item)
      ? const Fit(direct: true)
      : Fit(reason: item.format == null ? strings.noFormat : strings.noViewer(item.format!));

  @override
  Widget open(BuildContext context, Item item, AreytoApi api, {ProgressKeeper? progress}) =>
      StillPicture(key: ValueKey('still:${item.ref}'), item: item, api: api);
}

/// The most pixels a picture's longer side is asked and decoded at. A phone's graphics draw a larger one as nothing.
int get _most => switch (defaultTargetPlatform) {
  TargetPlatform.android || TargetPlatform.iOS => 4096,
  _ => 8192,
};

/// The sizes asked are whole steps of this, so that windows of nearly one size ask for one picture.
const int _step = 256;

/// How far past its own pixels a picture is zoomed before a larger one is asked for.
const double _closeUp = 1.2;

/// How long the zoom and the window rest before a larger picture is asked for, so that passing through a size does not.
const Duration _rest = Duration(milliseconds: 250);

/// One still, as the node gives it for this screen: the file itself where it is drawn here and is no larger, else a
/// picture made of it. Zoomed into, it is asked for larger, up to its own size. The item's small picture stands in its
/// place until it comes. Where the node has nothing that is drawn here it says which kind of file it is and offers it.
class StillPicture extends StatefulWidget {
  const StillPicture({super.key, required this.item, required this.api});

  final Item item;
  final AreytoApi api;

  @override
  State<StillPicture> createState() => _StillPictureState();
}

class _StillPictureState extends State<StillPicture> {
  late final bool _whole = mayMove(widget.item.format);

  /// The screen's longer side in pixels, in steps, and how far in the person zoomed.
  int _screen = 0;
  double _scale = 1;

  /// The longer side what is shown was asked at, and the one asked last; 0 when there is none.
  int _had = 0;
  int _asked = 0;

  /// Whether what is shown is at its own size: there is no larger one.
  bool _own = false;

  NodePicture? _shown;
  NodePicture? _loading;
  VoidCallback? _unlisten;
  Object? _failed;
  Timer? _resting;

  /// The item's small picture, once it is there, and what lets go of it.
  ImageProvider? _small;
  VoidCallback? _letGo;

  @override
  void initState() {
    super.initState();
    _standIn();
  }

  @override
  void dispose() {
    _resting?.cancel();
    _stop();
    _letGo?.call();
    super.dispose();
  }

  /// Takes the item's small picture, at a size a list has already read when there is one. One that may move has none
  /// here: it would be seen to stand still first.
  void _standIn() {
    final role = widget.item.artIn(const ['thumb']);
    if (role == null || _whole) return;
    NetworkImage at(int edge) =>
        NetworkImage(widget.api.artworkUrl(widget.item.ref, role, edge: edge), headers: widget.api.headers);
    final cache = PaintingBinding.instance.imageCache;
    final small = artEdges.reversed
        .map(at)
        .firstWhere((picture) => !cache.statusForKey(picture).untracked, orElse: () => at(512));
    final stream = small.resolve(ImageConfiguration.empty);
    final listener = ImageStreamListener((info, _) {
      info.dispose();
      if (_small == null) setState(() => _small = small);
    }, onError: (_, _) {});
    _letGo = () => stream.removeListener(listener);
    stream.addListener(listener);
  }

  /// Gives up on the picture being read.
  void _stop() {
    _unlisten?.call();
    _unlisten = null;
    _loading?.drop();
    _loading = null;
  }

  void _zoomed(double scale) {
    _scale = scale;
    _later();
  }

  void _later() {
    _resting?.cancel();
    _resting = Timer(_rest, _larger);
  }

  /// Told the size of the screen as it is laid out.
  void _sized(double pixels) {
    final screen = min((pixels / _step).ceil().clamp(1, _most) * _step, _most);
    if (screen == _screen) return;
    final first = _screen == 0;
    _screen = screen;
    if (!first) return _later();
    WidgetsBinding.instance.addPostFrameCallback((_) => _larger());
  }

  /// Asks for the picture the screen and the zoom want, when it is larger than the one there is.
  void _larger() {
    if (!mounted || _own || (_failed != null && _shown == null)) return;
    // The whole file is all there is to ask for.
    if (_whole && _asked > 0) return;
    var edge = _screen;
    while (edge < _most && _scale * _screen > edge * _closeUp) {
      edge *= 2;
    }
    edge = min(edge, _most);
    if (edge > _asked) _ask(edge);
  }

  void _ask(int edge) {
    _stop();
    _asked = edge;
    final picture = NodePicture(
      widget.api,
      widget.api.contentUrl(widget.item.ref, maxEdge: _whole ? null : edge),
      accept: drawnStills,
      longest: _most,
    );
    _loading = picture;
    final stream = picture.resolve(createLocalImageConfiguration(context));
    late final ImageStreamListener listener;
    void unlisten() => stream.removeListener(listener);
    listener = ImageStreamListener(
      (info, _) {
        final longer = max(info.image.width, info.image.height);
        info.dispose();
        if (_loading != picture) return;
        _loading = null;
        _unlisten = null;
        // A picture too large for the cache lives by its listeners: this one stays until the page's own has come.
        WidgetsBinding.instance.addPostFrameCallback((_) => unlisten());
        setState(() {
          _shown = picture;
          _had = edge;
          _own = _whole || longer < edge;
        });
      },
      onError: (error, _) {
        if (_loading != picture) return;
        _loading = null;
        _unlisten = null;
        unlisten();
        _asked = _had;
        // Over a smaller one there is nothing to say: that one stays.
        setState(() => _failed = error);
      },
    );
    _unlisten = unlisten;
    stream.addListener(listener);
  }

  void _retry() {
    setState(() => _failed = null);
    _larger();
  }

  Future<void> _download() async {
    try {
      await openLinkWhen(context, widget.api.ticket(widget.item.ref).then((ticket) => Uri.parse(ticket.url)));
    } on Object {
      if (mounted) setState(() => _notGiven = true);
    }
  }

  /// Whether the file was asked for and did not come.
  bool _notGiven = false;

  /// Whether asking again can bring another answer: the node was not reached, or was busy, or failed.
  static bool _mayPass(Object error) => error is ApiRefusal && error.status != 406;

  Widget _said(BuildContext context, Object error) {
    final passes = _mayPass(error);
    final why = error is ApiRefusal && !passes ? error.why : const <String>[];
    return Padding(
      padding: const EdgeInsets.all(24),
      child: Column(
        key: ValueKey(passes ? 'still-failed' : 'still-not-drawn'),
        mainAxisSize: MainAxisSize.min,
        children: [
          const Icon(Icons.broken_image_outlined, size: 48),
          const SizedBox(height: 12),
          Text(
            passes ? strings.pictureFailed : strings.pictureNotDrawn(widget.item.format),
            textAlign: TextAlign.center,
          ),
          for (final line in why)
            Padding(
              padding: const EdgeInsets.only(top: 4),
              child: Text(line, textAlign: TextAlign.center, style: Theme.of(context).textTheme.bodySmall),
            ),
          const SizedBox(height: 8),
          if (passes)
            FilledButton.tonalIcon(
              key: const ValueKey('still-retry'),
              onPressed: _retry,
              icon: const Icon(Icons.refresh),
              label: Text(strings.retry),
            )
          else
            FilledButton.tonalIcon(
              key: const ValueKey('still-download'),
              onPressed: _download,
              icon: const Icon(Icons.download_outlined),
              label: Text(strings.downloadFile),
            ),
          if (_notGiven)
            Padding(
              padding: const EdgeInsets.only(top: 8),
              child: Text(strings.fileNotGiven, key: const ValueKey('still-not-given')),
            ),
        ],
      ),
    );
  }

  static const Widget _waiting = Center(
    key: ValueKey('still-waiting'),
    child: SizedBox.square(dimension: 32, child: CircularProgressIndicator()),
  );

  /// Says over the small picture that it is not the one asked for.
  Widget get _coming => IgnorePointer(
    key: const ValueKey('still-coming'),
    child: Semantics(
      label: strings.sharperComing,
      child: const DecoratedBox(
        decoration: BoxDecoration(color: Colors.black54, shape: BoxShape.circle),
        child: Padding(
          padding: EdgeInsets.all(8),
          child: SizedBox.square(dimension: 16, child: CircularProgressIndicator(strokeWidth: 2)),
        ),
      ),
    ),
  );

  /// The small picture where the one asked for will be, with [over] on it.
  Widget _standing(ImageProvider small, [Widget? over]) => Stack(
    fit: StackFit.expand,
    children: [
      Image(image: small, key: const ValueKey('still-small'), fit: BoxFit.contain, gaplessPlayback: true),
      ?over,
    ],
  );

  Widget _picture(BuildContext context) => switch ((_shown, _failed, _small)) {
    // A picture at its own size keeps it when it is smaller than the window; one made for the screen fills it.
    (final shown?, _, _) => Image(
      image: shown,
      key: const ValueKey('still-screen'),
      fit: _own ? BoxFit.scaleDown : BoxFit.contain,
      gaplessPlayback: true,
    ),
    (_, final failed?, final small?) => _standing(
      small,
      Center(
        child: DecoratedBox(
          decoration: BoxDecoration(
            color: Theme.of(context).colorScheme.surface.withValues(alpha: 0.85),
            borderRadius: BorderRadius.circular(12),
          ),
          child: _said(context, failed),
        ),
      ),
    ),
    (_, final failed?, _) => Center(child: _said(context, failed)),
    (_, _, final small?) => _standing(small),
    _ => _waiting,
  };

  @override
  Widget build(BuildContext context) {
    final set = StillSetScope.maybeOf(context);
    return LayoutBuilder(
      builder: (context, box) {
        _sized(box.biggest.longestSide * (MediaQuery.maybeDevicePixelRatioOf(context) ?? 1));
        return Stack(
          fit: StackFit.expand,
          children: [
            StillView(
              onNext: set?.onNext,
              onPrevious: set?.onPrevious,
              onScale: _zoomed,
              child: SizedBox.expand(child: _picture(context)),
            ),
            if (_small != null && _shown == null && _failed == null) Positioned(left: 16, bottom: 16, child: _coming),
          ],
        );
      },
    );
  }
}
