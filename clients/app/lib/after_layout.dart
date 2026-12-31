import 'package:flutter/scheduler.dart';
import 'package:flutter/widgets.dart';

/// Runs [then] now, or once the frame is drawn when called while one is built or laid out, where nothing may be marked
/// to build again. A list that no longer fills its place scrolls, and says so, while it is laid out.
void afterLayout(BuildContext context, VoidCallback then) {
  if (SchedulerBinding.instance.schedulerPhase != SchedulerPhase.persistentCallbacks) return then();
  SchedulerBinding.instance.addPostFrameCallback((_) {
    if (context.mounted) then();
  });
}
