import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';

/// What the player's code makes for playing on devices, once it is here.
abstract interface class Devices {
  /// The bar of what plays on a device or is on its way there.
  Widget bar();

  /// Holds a session the person already has: nothing on the device is moved, started or stopped.
  Future<void> takeUp(TargetSession session);

  /// Ends what plays on the device, and what was on its way there, and answers once the node was told.
  Future<void> leave();

  void dispose();
}

/// Playing on another device as one sign-in has it: beside its [api], outliving the pages. The code that draws and
/// moves it is a part loaded when first needed; this is what the app holds before that.
class Casting {
  Casting({required this.api, required this.load, required this.messenger, required this.onOpen});

  final AreytoApi api;

  /// Loads the player's code.
  final Future<void> Function() load;

  /// Where what a move came to is said.
  final GlobalKey<ScaffoldMessengerState> messenger;

  /// Shows the player's page of an item.
  final void Function(String ref) onOpen;

  /// Whether there is something on a device, or on its way there.
  final ValueNotifier<bool> showing = ValueNotifier(false);

  /// Made by whatever needs it first, a page's player or [find].
  Devices? devices;
  bool _gone = false;

  /// The sessions the node answered as the person signed in.
  Future<void>? _listed;

  /// The item taken up, until it is held or given up on.
  (String, Future<void>)? _taking;

  /// The take-up of [find], which [leave] waits for: what it holds is stopped too.
  Future<void>? _found;

  /// Takes up what the person still has on a device, as after signing in.
  Future<void> find(Devices Function(Casting casting) make) => _found = _find(make);

  Future<void> _find(Devices Function(Casting casting) make) async {
    final asked = api.sessions();
    _listed = asked.then<void>((_) {}, onError: (Object _) {});
    try {
      final held = (await asked).where((s) => s.yours && !s.over && s.destination.kind == 'receiver').firstOrNull;
      if (held == null || _gone) return;
      final taken = () async {
        await load();
        if (!_gone) await (devices ??= make(this)).takeUp(held);
      }();
      _taking = (held.item, taken);
      await taken;
    } on Object {
      // Nothing is held: the button still sends.
    } finally {
      _taking = null;
    }
  }

  /// Completes once it is known whether [ref] plays on a device, so that it is not opened here as well.
  Future<void> known(String ref) async {
    await _listed;
    // The list's answer is read by [find] first.
    await null;
    if (_taking case (final item, final taken) when item == ref) await taken.catchError((Object _) {});
  }

  /// Its words are not selectable: it comes to pages under the one shown, which have no layout to order them by.
  Widget? bar() => showing.value && devices != null ? SelectionContainer.disabled(child: devices!.bar()) : null;

  Future<void> leave() async {
    await _found;
    await devices?.leave();
  }

  void dispose() {
    if (_gone) return;
    _gone = true;
    devices?.dispose();
    showing.dispose();
  }
}

/// [child] with the bar of what plays elsewhere under it, while there is one.
class CastingDock extends StatelessWidget {
  const CastingDock({super.key, required this.casting, required this.child});

  final Casting casting;
  final Widget child;

  @override
  Widget build(BuildContext context) => ValueListenableBuilder<bool>(
    valueListenable: casting.showing,
    child: child,
    builder: (context, _, child) {
      final bar = casting.bar();
      return Column(
        children: [
          Expanded(
            child: MediaQuery.removePadding(context: context, removeBottom: bar != null, child: child!),
          ),
          if (bar != null) SafeArea(top: false, child: bar),
        ],
      );
    },
  );
}
