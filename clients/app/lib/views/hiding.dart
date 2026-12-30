import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../strings.dart';
import 'failed.dart';

/// Whose view hiding an item takes it out of: the asking person's own, or everyone's.
enum HideScope { me, everyone }

/// One choice an item's menu offers: hide it, or show it again, for [scope].
class HideChoice {
  const HideChoice(this.scope, {required this.hide});

  final HideScope scope;
  final bool hide;

  /// The opposite choice: what Undo does.
  HideChoice get undone => HideChoice(scope, hide: !hide);

  /// What the menu calls it.
  String get label => switch ((scope, hide)) {
    (HideScope.me, true) => strings.hideForMe,
    (HideScope.me, false) => strings.showForMe,
    (HideScope.everyone, true) => strings.hideForEveryone,
    (HideScope.everyone, false) => strings.showForEveryone,
  };

  /// What the notice says once it is done.
  String get done => switch ((scope, hide)) {
    (HideScope.me, true) => strings.hiddenForMe,
    (HideScope.me, false) => strings.shownForMe,
    (HideScope.everyone, true) => strings.hiddenForEveryone,
    (HideScope.everyone, false) => strings.shownForEveryone,
  };

  /// The key a menu entry is found by.
  String get key => 'hide:${scope.name}:${hide ? 'hide' : 'show'}';
}

/// What [item]'s menu offers: hide it or show it again for the person, and, when [forEveryone], for everyone.
List<HideChoice> hideChoices(Item item, {required bool forEveryone}) => [
  HideChoice(HideScope.me, hide: !item.hiddenForMe),
  if (forEveryone) HideChoice(HideScope.everyone, hide: item.visibility == 'shown'),
];

/// Carries out [choice]; for the person's own view, answers their state as the node kept it.
Future<UserState?> _carryOut(AreytoApi api, Item item, HideChoice choice) async {
  switch (choice.scope) {
    case HideScope.me:
      return api.setHidden(item.ref, choice.hide);
    case HideScope.everyone:
      await api.setVisibility(item.ref, choice.hide ? 'hidden' : 'shown');
      return null;
  }
}

/// Told each choice carried out: the one asked for, then its opposite when undone; with the person's state as kept
/// when it was their own view.
typedef HideChanged = void Function(HideChoice done, UserState? state);

/// Carries out [choice] on [item], then says so in a notice whose Undo carries out the opposite; [onChanged] is told
/// each. A refusal is said in a notice instead.
Future<void> applyHide(
  ScaffoldMessengerState messenger,
  AreytoApi api,
  Item item,
  HideChoice choice, {
  HideChanged? onChanged,
}) async {
  void refused(ApiRefusal e) => messenger.showSnackBar(SnackBar(content: Text(failureWords(e))));
  final UserState? state;
  try {
    state = await _carryOut(api, item, choice);
  } on ApiRefusal catch (e) {
    refused(e);
    return;
  }
  onChanged?.call(choice, state);
  messenger
    ..hideCurrentSnackBar()
    ..showSnackBar(
      SnackBar(
        key: const ValueKey('hide-notice'),
        content: Text(choice.done),
        action: SnackBarAction(
          key: const ValueKey('hide-undo'),
          label: strings.undo,
          onPressed: () async {
            try {
              final state = await _carryOut(api, item, choice.undone);
              onChanged?.call(choice.undone, state);
            } on ApiRefusal catch (e) {
              refused(e);
            }
          },
        ),
      ),
    );
}

/// The menu of [item] opened where a long press or a secondary click was, [at]: its hiding choices.
Future<void> showItemMenu(
  BuildContext context,
  AreytoApi api,
  Item item,
  Offset at, {
  required bool forEveryone,
  HideChanged? onChanged,
}) async {
  final messenger = ScaffoldMessenger.of(context);
  final overlay = Overlay.of(context, rootOverlay: true).context.findRenderObject()! as RenderBox;
  final choice = await showMenu<HideChoice>(
    context: context,
    useRootNavigator: true,
    position: RelativeRect.fromRect(at & const Size(1, 1), Offset.zero & overlay.size),
    items: [
      for (final c in hideChoices(item, forEveryone: forEveryone))
        PopupMenuItem(key: ValueKey(c.key), value: c, child: Text(c.label)),
    ],
  );
  if (choice != null) await applyHide(messenger, api, item, choice, onChanged: onChanged);
}

/// An item's menu as a button, reachable by keyboard as by touch: its hiding choices.
class ItemMenuButton extends StatelessWidget {
  const ItemMenuButton({super.key, required this.item, required this.api, required this.forEveryone, this.onChanged});

  final Item item;
  final AreytoApi api;

  /// Whether the person may hide it for everyone.
  final bool forEveryone;
  final HideChanged? onChanged;

  @override
  Widget build(BuildContext context) => PopupMenuButton<HideChoice>(
    useRootNavigator: true,
    key: const ValueKey('item-menu'),
    tooltip: strings.itemMenu,
    icon: const Icon(Icons.more_vert),
    onSelected: (c) => applyHide(ScaffoldMessenger.of(context), api, item, c, onChanged: onChanged),
    itemBuilder: (_) => [
      for (final c in hideChoices(item, forEveryone: forEveryone))
        PopupMenuItem(key: ValueKey(c.key), value: c, child: Text(c.label)),
    ],
  );
}

/// The plain mark of an item out of the person's view, shown when hidden items are listed.
class HiddenMark extends StatelessWidget {
  const HiddenMark({super.key});

  @override
  Widget build(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    return DecoratedBox(
      decoration: BoxDecoration(color: scheme.surface.withValues(alpha: 0.85), borderRadius: BorderRadius.circular(6)),
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 2),
        child: Row(
          mainAxisSize: MainAxisSize.min,
          children: [
            Icon(Icons.visibility_off_outlined, size: 14, color: scheme.onSurface),
            const SizedBox(width: 4),
            Text(strings.hiddenMark, style: Theme.of(context).textTheme.labelSmall),
          ],
        ),
      ),
    );
  }
}
