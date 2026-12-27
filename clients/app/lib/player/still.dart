import 'package:material_ui/material_ui.dart';

import '../strings.dart';

/// The chrome of a single still: fit, zoom and pan, and the next and previous in the set when there are any.
class StillView extends StatefulWidget {
  const StillView({super.key, required this.child, this.onNext, this.onPrevious, this.onScale});

  final Widget child;
  final VoidCallback? onNext;
  final VoidCallback? onPrevious;

  /// Told how far in the picture is zoomed, 1 being fitted, as it changes.
  final ValueChanged<double>? onScale;

  @override
  State<StillView> createState() => _StillViewState();
}

class _StillViewState extends State<StillView> {
  final TransformationController _zoom = TransformationController();

  @override
  void initState() {
    super.initState();
    _zoom.addListener(() => widget.onScale?.call(_zoom.value.getMaxScaleOnAxis()));
  }

  @override
  void dispose() {
    _zoom.dispose();
    super.dispose();
  }

  @override
  Widget build(BuildContext context) => Stack(
    children: [
      Positioned.fill(
        child: InteractiveViewer(
          transformationController: _zoom,
          maxScale: 8,
          child: Center(child: widget.child),
        ),
      ),
      Positioned(
        right: 8,
        bottom: 8,
        child: Row(
          children: [
            if (widget.onPrevious != null)
              IconButton(tooltip: strings.previous, icon: const Icon(Icons.chevron_left), onPressed: widget.onPrevious),
            IconButton(
              tooltip: strings.fit,
              icon: const Icon(Icons.fit_screen),
              onPressed: () => _zoom.value = Matrix4.identity(),
            ),
            if (widget.onNext != null)
              IconButton(tooltip: strings.next, icon: const Icon(Icons.chevron_right), onPressed: widget.onNext),
          ],
        ),
      ),
    ],
  );
}
