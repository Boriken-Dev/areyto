import 'package:flutter/widgets.dart';

import '../after_layout.dart';

/// Calls [onNear] each time the list in [child] moves or changes size with its end near: it was scrolled there, or its
/// place grew over what is loaded.
class NearEnd extends StatelessWidget {
  const NearEnd({required this.onNear, required this.child, this.apart = false, super.key});

  final VoidCallback onNear;
  final Widget child;

  /// Whether this list is not the page's own, so that nothing above hears of it.
  final bool apart;

  bool _moved(BuildContext context, ScrollMetrics list, int depth) {
    if (depth == 0 && list.axis == Axis.vertical && list.extentAfter < 800) afterLayout(context, onNear);
    return apart;
  }

  @override
  Widget build(BuildContext context) => NotificationListener<ScrollMetricsNotification>(
    onNotification: (n) => _moved(context, n.metrics, n.depth),
    child: NotificationListener<ScrollNotification>(
      onNotification: (n) => _moved(context, n.metrics, n.depth),
      child: child,
    ),
  );
}
