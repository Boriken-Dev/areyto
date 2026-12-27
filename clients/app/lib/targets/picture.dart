import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../player/progress.dart';
import '../player/still.dart';
import '../strings.dart';
import '../views/artwork.dart';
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

/// A still picture (output `image`), decoded by the platform from the node's ticketed stream.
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
      TicketedPicture(key: ValueKey('still:${item.ref}'), item: item, api: api);
}

/// The formats whose file may move, which the node's picture of it does not.
const Set<String> _mayMove = {'image/gif', 'image/webp', 'image/apng', 'image/avif'};

/// The longest side a picture is decoded at: a larger one is past what a phone's graphics take, and is drawn as nothing.
const int _longestSide = 4096;

/// How far in a person zooms before the file itself is read.
const double _closeUp = 1.2;

/// One still: the node's picture of it at the screen's size at once, and the file itself, read through a ticket, once it
/// is looked at closer than that picture is good for. Where the node has no picture of it the file is read at once; when
/// that fails to load it says so, with a way to try again on a new ticket.
class TicketedPicture extends StatefulWidget {
  const TicketedPicture({super.key, required this.item, required this.api});

  final Item item;
  final AreytoApi api;

  @override
  State<TicketedPicture> createState() => _TicketedPictureState();
}

class _TicketedPictureState extends State<TicketedPicture> {
  /// The role of the picture the node made from the file itself; null when it has none, or it did not load.
  late String? _role = widget.item.artIn(const ['thumb']);
  Future<Ticket>? _ticket;
  int _attempt = 0;

  /// Reads the file itself, once.
  void _whole() {
    _ticket ??= widget.api.ticket(widget.item.ref);
  }

  void _retry() => setState(() {
    _attempt++;
    _ticket = widget.api.ticket(widget.item.ref);
  });

  void _zoomed(double scale) {
    if (scale > _closeUp && _ticket == null) setState(_whole);
  }

  Widget _failed() => Center(
    child: Column(
      key: const ValueKey('still-failed'),
      mainAxisSize: MainAxisSize.min,
      children: [
        const Icon(Icons.broken_image_outlined, size: 48),
        const SizedBox(height: 12),
        Text(strings.pictureFailed),
        const SizedBox(height: 8),
        FilledButton.tonalIcon(
          key: const ValueKey('still-retry'),
          onPressed: _retry,
          icon: const Icon(Icons.refresh),
          label: Text(strings.retry),
        ),
      ],
    ),
  );

  static const Widget _waiting = Center(
    key: ValueKey('still-waiting'),
    child: SizedBox.square(dimension: 32, child: CircularProgressIndicator()),
  );

  /// The picture once it is there, [meanwhile] until then.
  static ImageFrameBuilder _after(Widget meanwhile) =>
      (_, child, frame, sync) => sync || frame != null ? child : meanwhile;

  /// The file itself; [over] the node's picture, which stays when this does not load.
  Widget _file(BoxFit fit, {required bool over}) {
    final meanwhile = over ? const SizedBox.expand() : _waiting;
    final failed = over ? const SizedBox.expand() : _failed();
    return FutureBuilder<Ticket>(
      future: _ticket,
      builder: (context, ticket) => switch (ticket) {
        AsyncSnapshot(hasData: true, :final data?) => Image(
          image: ResizeImage(
            NetworkImage(data.url),
            width: _longestSide,
            height: _longestSide,
            policy: ResizeImagePolicy.fit,
          ),
          key: ValueKey('still-image:$_attempt'),
          fit: fit,
          frameBuilder: _after(meanwhile),
          errorBuilder: (_, _, _) => failed,
        ),
        AsyncSnapshot(hasError: true) => failed,
        _ => meanwhile,
      },
    );
  }

  @override
  Widget build(BuildContext context) {
    final set = StillSetScope.maybeOf(context);
    return LayoutBuilder(
      builder: (context, box) {
        final longer = box.biggest.longestSide;
        final pixels = longer * (MediaQuery.maybeDevicePixelRatioOf(context) ?? 1);
        final role = _role;
        if (role == null || pixels > artEdges.last || _mayMove.contains(widget.item.format?.toLowerCase())) _whole();
        // A small picture keeps its size. Where the node's largest is smaller than the window both fill it, or the
        // picture would grow when the file comes.
        final fit = longer > artEdges.last ? BoxFit.contain : BoxFit.scaleDown;
        return StillView(
          onNext: set?.onNext,
          onPrevious: set?.onPrevious,
          onScale: _zoomed,
          child: SizedBox.expand(
            child: Stack(
              fit: StackFit.expand,
              children: [
                if (role != null)
                  Image.network(
                    widget.api.artworkUrl(widget.item.ref, role, edge: artEdgeFor(pixels)),
                    key: const ValueKey('still-screen'),
                    headers: widget.api.headers,
                    fit: fit,
                    gaplessPlayback: true,
                    frameBuilder: _after(_waiting),
                    errorBuilder: (_, _, _) {
                      WidgetsBinding.instance.addPostFrameCallback((_) {
                        if (mounted && _role != null) setState(() => _role = null);
                      });
                      return _waiting;
                    },
                  ),
                if (_ticket != null) _file(fit, over: role != null),
              ],
            ),
          ),
        );
      },
    );
  }
}
