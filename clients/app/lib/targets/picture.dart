import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../player/progress.dart';
import '../player/still.dart';
import '../strings.dart';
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

/// One still, read through a ticket; when it fails to load it says so, with a way to try again on a new ticket.
class TicketedPicture extends StatefulWidget {
  const TicketedPicture({super.key, required this.item, required this.api});

  final Item item;
  final AreytoApi api;

  @override
  State<TicketedPicture> createState() => _TicketedPictureState();
}

class _TicketedPictureState extends State<TicketedPicture> {
  late Future<Ticket> _ticket = widget.api.ticket(widget.item.ref);
  int _attempt = 0;

  void _retry() => setState(() {
    _attempt++;
    _ticket = widget.api.ticket(widget.item.ref);
  });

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

  @override
  Widget build(BuildContext context) {
    final set = StillSetScope.maybeOf(context);
    return FutureBuilder<Ticket>(
      future: _ticket,
      builder: (context, ticket) => switch (ticket) {
        AsyncSnapshot(hasData: true, :final data?) => StillView(
          onNext: set?.onNext,
          onPrevious: set?.onPrevious,
          child: Image.network(
            data.url,
            key: ValueKey('still-image:$_attempt'),
            fit: BoxFit.contain,
            loadingBuilder: (context, child, progress) => progress == null
                ? child
                : const Center(child: SizedBox.square(dimension: 32, child: CircularProgressIndicator())),
            errorBuilder: (_, _, _) => _failed(),
          ),
        ),
        AsyncSnapshot(hasError: true) => _failed(),
        _ => Center(child: Text(strings.loading)),
      },
    );
  }
}
