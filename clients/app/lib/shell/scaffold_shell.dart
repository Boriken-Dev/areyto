import 'package:material_ui/material_ui.dart';

import '../layout_store.dart';

/// How much room a window gives, by its width: a phone held upright, a tablet or a phone on its side, a desktop.
enum LayoutClass {
  /// Under 600: a bottom bar, two or three columns.
  compact,

  /// 600 to 840: a rail.
  medium,

  /// 840 and over: an extended rail, more columns.
  expanded;

  /// The class of a window [width] logical pixels wide.
  static LayoutClass of(double width) => width < 600
      ? LayoutClass.compact
      : width < 840
      ? LayoutClass.medium
      : LayoutClass.expanded;

  /// The class of the window [context] is drawn in.
  static LayoutClass at(BuildContext context) => of(MediaQuery.sizeOf(context).width);
}

/// One section of the app: its name, its icons and what it shows.
class ShellSection {
  const ShellSection({
    required this.id,
    required this.title,
    required this.icon,
    required this.builder,
    this.selectedIcon,
  });

  final String id;
  final String title;
  final IconData icon;
  final IconData? selectedIcon;
  final WidgetBuilder builder;
}

/// An action the frame offers from every section: search, or the account's menu.
class ShellAction {
  const ShellAction({required this.title, required this.icon, required VoidCallback this.onPressed, this.key})
    : menu = const [],
      header = null;

  /// A button that opens a menu of [menu], under [header] when given (a line that does nothing, such as who is signed
  /// in); [title] is its tooltip and what a screen reader says of it.
  const ShellAction.menu({required this.title, required this.icon, required this.menu, this.header, this.key})
    : onPressed = null;

  final Key? key;
  final String title;
  final IconData icon;
  final VoidCallback? onPressed;
  final List<ShellMenuEntry> menu;
  final String? header;
}

/// One entry of a [ShellAction.menu].
class ShellMenuEntry {
  const ShellMenuEntry({required this.title, required this.icon, required this.onSelected, this.key});

  final Key? key;
  final String title;
  final IconData icon;
  final VoidCallback onSelected;
}

/// [action] as a button: an icon that acts, or one that opens its menu.
Widget _actionButton(ShellAction action) {
  if (action.menu.isEmpty) {
    return IconButton(key: action.key, tooltip: action.title, icon: Icon(action.icon), onPressed: action.onPressed);
  }
  final header = action.header;
  return PopupMenuButton<ShellMenuEntry>(
    useRootNavigator: true,
    key: action.key,
    tooltip: action.title,
    icon: Icon(action.icon),
    onSelected: (entry) => entry.onSelected(),
    itemBuilder: (context) => [
      if (header != null) ...[
        PopupMenuItem<ShellMenuEntry>(
          enabled: false,
          child: Text(
            header,
            maxLines: 1,
            overflow: TextOverflow.ellipsis,
            style: Theme.of(context).textTheme.titleSmall?.copyWith(color: Theme.of(context).colorScheme.onSurface),
          ),
        ),
        const PopupMenuDivider(),
      ],
      for (final entry in action.menu)
        PopupMenuItem<ShellMenuEntry>(
          key: entry.key,
          value: entry,
          child: Row(
            children: [
              Icon(entry.icon),
              const SizedBox(width: 12),
              Flexible(child: Text(entry.title, overflow: TextOverflow.ellipsis)),
            ],
          ),
        ),
    ],
  );
}

/// The keys the frame's parts are found by.
abstract final class ShellKeys {
  static const Key bar = ValueKey('shell-bar');
  static const Key rail = ValueKey('shell-rail');
  static const Key more = ValueKey('shell-more');
  static const Key railToggle = ValueKey('shell-rail-toggle');
}

/// An adaptive frame with a switch between sections, by [LayoutClass]: a bottom bar under a see-through top bar on a
/// phone, a rail on a tablet, an extended rail on a desktop. Sections are drawn edge to edge: the top bar's height is
/// added to their top padding, so a picture may run under it while text stays clear. It knows nothing of what the
/// sections show; caney's shell (`ShellFrame`, `SectionRail`) replaces this file when caney ships one.
class ScaffoldShell extends StatefulWidget {
  const ScaffoldShell({
    super.key,
    required this.title,
    required this.sections,
    this.primary,
    this.actions = const [],
    this.maxBarSections = 5,
    this.layout,
    this.expandLabel = 'Show names',
    this.collapseLabel = 'Icons only',
    this.selected,
    this.onSelected,
    this.dock,
  });

  /// The id of the section shown, when the app owns it (from the page's address); the frame's own choice when unset.
  final String? selected;

  /// Told of the section the person chose, when the app owns the choice; the frame then shows what [selected] says.
  final ValueChanged<String>? onSelected;

  /// What stands under the sections, above a phone's bottom bar.
  final Widget? dock;

  final String title;
  final List<ShellSection> sections;

  /// The action one tap away everywhere (search): beside the title on a phone, at the head of the rail.
  final ShellAction? primary;

  /// The other actions: on the top bar on a phone, at the foot of the rail.
  final List<ShellAction> actions;

  /// The most sections the bottom bar shows; the rest are under "more".
  final int maxBarSections;

  /// Keeps whether the rail shows its names (`shell:rail`, `names` or `icons`); by width alone when unset.
  final LayoutStore? layout;

  /// The rail's button that shows its names, and the one that hides them.
  final String expandLabel;
  final String collapseLabel;

  @override
  State<ScaffoldShell> createState() => _ScaffoldShellState();
}

class _ScaffoldShellState extends State<ScaffoldShell> {
  int _at = 0;

  /// The ids of the sections shown so far.
  final Set<String> _visited = {};

  void _go(int index) {
    final chosen = widget.onSelected;
    if (chosen != null && index < widget.sections.length) {
      chosen(widget.sections[index].id);
    } else {
      setState(() => _at = index);
    }
  }

  /// The section shown: the one [ScaffoldShell.selected] names, else the frame's own choice.
  int get _shown {
    final id = widget.selected;
    final at = id == null ? -1 : widget.sections.indexWhere((s) => s.id == id);
    return at >= 0 ? at : _at;
  }

  /// Whether the rail shows its names: the person's choice, else whether the window is wide.
  bool _named(LayoutClass layout) => switch (widget.layout?.read(_railKey)) {
    'names' => true,
    'icons' => false,
    _ => layout == LayoutClass.expanded,
  };

  static const String _railKey = 'shell:rail';

  void _toggleRail(bool named) {
    final store = widget.layout;
    if (store == null) return;
    setState(() => store.write(_railKey, named ? 'icons' : 'names'));
  }

  @override
  Widget build(BuildContext context) {
    final sections = widget.sections;
    final at = _shown.clamp(0, sections.isEmpty ? 0 : sections.length - 1);
    final layout = LayoutClass.at(context);
    if (sections.isNotEmpty) _visited.add(sections[at].id);
    // A section is built the first time it is shown, so opening the app reads one section, not all; once built it
    // stays, its place kept. Only the shown one has its tickers on: a section reads that to refresh when shown again.
    final body = sections.isEmpty
        ? const SizedBox()
        : IndexedStack(
            index: at,
            children: [
              for (final (i, s) in sections.indexed)
                TickerMode(
                  key: ValueKey('section:${s.id}'),
                  enabled: i == at,
                  child: _visited.contains(s.id) ? Builder(builder: s.builder) : const SizedBox(),
                ),
            ],
          );
    // A rail needs two destinations; with fewer the phone's frame serves at any width.
    final railed = sections.length >= 2 && layout != LayoutClass.compact;
    final bar = railed || sections.length < 2 ? null : _bottomBar(context, at);
    // One frame for every width, so that the body keeps its place in the tree, and with it its state.
    return Scaffold(
      extendBodyBehindAppBar: true,
      appBar: railed ? null : _topBar(context),
      body: Row(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (railed) _rail(context, at, extended: _named(layout)),
          Expanded(key: const ValueKey('shell-body'), child: body),
        ],
      ),
      bottomNavigationBar: _foot(widget.dock, bar),
    );
  }

  /// A column whether or not there is a [dock], so that the bar under it keeps its state.
  Widget? _foot(Widget? dock, Widget? bar) => dock == null && bar == null
      ? null
      : Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            if (dock != null) bar == null ? SafeArea(top: false, child: dock) : dock,
            ?bar,
          ],
        );

  PreferredSizeWidget _topBar(BuildContext context) {
    final scheme = Theme.of(context).colorScheme;
    return AppBar(
      toolbarHeight: 56,
      // See-through over a picture at the top; solid once the section scrolls under it, so its words stay clear.
      backgroundColor: WidgetStateColor.resolveWith(
        (states) =>
            states.contains(WidgetState.scrolledUnder) ? scheme.surface.withValues(alpha: 0.94) : Colors.transparent,
      ),
      title: Text(widget.title, style: const TextStyle(fontWeight: FontWeight.w800, letterSpacing: 0.5)),
      flexibleSpace: DecoratedBox(
        decoration: BoxDecoration(
          gradient: LinearGradient(
            begin: Alignment.topCenter,
            end: Alignment.bottomCenter,
            colors: [scheme.surface.withValues(alpha: 0.85), scheme.surface.withValues(alpha: 0)],
          ),
        ),
      ),
      actions: [
        for (final a in [?widget.primary, ...widget.actions]) _actionButton(a),
        const SizedBox(width: 4),
      ],
    );
  }

  Widget _bottomBar(BuildContext context, int at) {
    final sections = widget.sections;
    final overflow = sections.length > widget.maxBarSections;
    final shown = overflow ? sections.take(widget.maxBarSections - 1).toList() : sections;
    final selected = at < shown.length ? at : shown.length;
    return SelectionContainer.disabled(
      child: NavigationBar(
        key: ShellKeys.bar,
        selectedIndex: selected,
        onDestinationSelected: (i) => i < shown.length ? _go(i) : _more(context, shown.length),
        destinations: [
          for (final s in shown)
            NavigationDestination(
              icon: Icon(s.icon),
              selectedIcon: Icon(s.selectedIcon ?? s.icon),
              label: s.title,
              tooltip: s.title,
            ),
          if (overflow)
            NavigationDestination(
              key: ShellKeys.more,
              icon: const Icon(Icons.more_horiz),
              label: MaterialLocalizations.of(context).moreButtonTooltip,
            ),
        ],
      ),
    );
  }

  /// The sections the bottom bar has no room for, from [from] on, in a sheet.
  Future<void> _more(BuildContext context, int from) => showModalBottomSheet<void>(
    context: context,
    useRootNavigator: true,
    useSafeArea: true,
    builder: (sheet) => ListView(
      shrinkWrap: true,
      children: [
        for (var i = from; i < widget.sections.length; i++)
          ListTile(
            minTileHeight: 56,
            leading: Icon(widget.sections[i].icon),
            title: Text(widget.sections[i].title),
            selected: i == _shown,
            onTap: () {
              Navigator.of(sheet).pop();
              _go(i);
            },
          ),
      ],
    ),
  );

  Widget _rail(BuildContext context, int at, {required bool extended}) {
    final sections = widget.sections;
    final theme = Theme.of(context);
    final primary = widget.primary;
    return SafeArea(
      right: false,
      child: SelectionContainer.disabled(
        child: NavigationRail(
          key: ShellKeys.rail,
          extended: extended,
          minExtendedWidth: 220,
          selectedIndex: sections.isEmpty ? null : at,
          labelType: extended ? NavigationRailLabelType.none : NavigationRailLabelType.all,
          onDestinationSelected: _go,
          leading: Column(
            crossAxisAlignment: extended ? CrossAxisAlignment.start : CrossAxisAlignment.center,
            children: [
              if (widget.layout != null)
                Padding(
                  padding: EdgeInsets.only(left: extended ? 8 : 0, top: 4),
                  child: IconButton(
                    key: ShellKeys.railToggle,
                    tooltip: extended ? widget.collapseLabel : widget.expandLabel,
                    icon: Icon(extended ? Icons.menu_open : Icons.menu),
                    onPressed: () => _toggleRail(extended),
                  ),
                ),
              Padding(
                padding: EdgeInsets.fromLTRB(extended ? 16 : 0, 12, 0, 12),
                child: Text(
                  extended ? widget.title : widget.title.characters.first.toUpperCase(),
                  style: theme.textTheme.titleLarge?.copyWith(
                    fontWeight: FontWeight.w800,
                    color: theme.colorScheme.primary,
                    letterSpacing: 0.5,
                  ),
                ),
              ),
              if (primary != null)
                extended
                    ? Padding(
                        padding: const EdgeInsets.only(left: 12, bottom: 8),
                        child: FilledButton.tonalIcon(
                          key: primary.key,
                          onPressed: primary.onPressed,
                          icon: Icon(primary.icon),
                          label: Text(primary.title),
                        ),
                      )
                    : Padding(
                        padding: const EdgeInsets.only(bottom: 8),
                        child: IconButton.filledTonal(
                          key: primary.key,
                          tooltip: primary.title,
                          icon: Icon(primary.icon),
                          onPressed: primary.onPressed,
                        ),
                      ),
            ],
          ),
          trailing: Expanded(
            child: Align(
              alignment: Alignment.bottomCenter,
              child: Padding(
                padding: const EdgeInsets.only(bottom: 12),
                child: Column(
                  mainAxisSize: MainAxisSize.min,
                  children: [for (final a in widget.actions) _actionButton(a)],
                ),
              ),
            ),
          ),
          destinations: [
            for (final s in sections)
              NavigationRailDestination(
                icon: Icon(s.icon),
                selectedIcon: Icon(s.selectedIcon ?? s.icon),
                label: Text(s.title, overflow: TextOverflow.ellipsis),
              ),
          ],
        ),
      ),
    );
  }
}

/// Calls [shownAgain] when the shell, or a page closed over it, shows this section again: what it shows is kept, and
/// read anew. The shell keeps tickers on only in the section it shows, and a page over it turns them off below.
mixin ShownAgain<T extends StatefulWidget> on State<T> {
  bool? _shown;

  /// Reads again what the section shows, keeping it on screen meanwhile.
  void shownAgain();

  /// Whether the section is on screen now, with no page over it.
  bool get isShown => _shown ?? true;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    final shown = TickerMode.valuesOf(context).enabled;
    if (_shown == false && shown) shownAgain();
    _shown = shown;
  }
}
