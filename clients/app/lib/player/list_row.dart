import 'package:flutter/widgets.dart';

/// A row brought into sight as its list opens: the one that is on, which also takes the keyboard by `autofocus`. Its
/// list is a column that what holds it scrolls.
class InSight extends StatefulWidget {
  const InSight({super.key, required this.child});

  final Widget child;

  @override
  State<InSight> createState() => _InSightState();
}

class _InSightState extends State<InSight> {
  @override
  void initState() {
    super.initState();
    WidgetsBinding.instance.addPostFrameCallback((_) {
      if (mounted) Scrollable.ensureVisible(context, alignment: 0.5);
    });
  }

  @override
  Widget build(BuildContext context) => widget.child;
}
