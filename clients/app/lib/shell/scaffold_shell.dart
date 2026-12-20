import 'package:material_ui/material_ui.dart';

/// One section of the app: its name, its icon and what it shows.
class ShellSection {
  const ShellSection({required this.id, required this.title, required this.icon, required this.builder});

  final String id;
  final String title;
  final IconData icon;
  final WidgetBuilder builder;
}

/// A plain frame with a switch between sections: a rail when wide, a bar when narrow. It stands in for caney's shell
/// (`ShellFrame`, `SectionRail`), which replaces this file when caney ships it; nothing else depends on its insides.
class ScaffoldShell extends StatefulWidget {
  const ScaffoldShell({super.key, required this.title, required this.sections, this.actions = const []});

  final String title;
  final List<ShellSection> sections;
  final List<Widget> actions;

  @override
  State<ScaffoldShell> createState() => _ScaffoldShellState();
}

class _ScaffoldShellState extends State<ScaffoldShell> {
  int _at = 0;

  @override
  Widget build(BuildContext context) {
    final sections = widget.sections;
    final at = _at.clamp(0, sections.isEmpty ? 0 : sections.length - 1);
    final body = sections.isEmpty
        ? const SizedBox()
        : IndexedStack(
            index: at,
            children: [for (final s in sections) Builder(key: ValueKey('section:${s.id}'), builder: s.builder)],
          );
    final wide = MediaQuery.sizeOf(context).width >= 720;
    final canSwitch = sections.length > 1;
    return Scaffold(
      appBar: AppBar(title: Text(widget.title), actions: widget.actions),
      body: wide && canSwitch
          ? Row(
              children: [
                NavigationRail(
                  selectedIndex: at,
                  labelType: NavigationRailLabelType.all,
                  onDestinationSelected: (i) => setState(() => _at = i),
                  destinations: [
                    for (final s in sections) NavigationRailDestination(icon: Icon(s.icon), label: Text(s.title)),
                  ],
                ),
                const VerticalDivider(width: 1),
                Expanded(child: body),
              ],
            )
          : body,
      bottomNavigationBar: !wide && canSwitch
          ? NavigationBar(
              selectedIndex: at,
              onDestinationSelected: (i) => setState(() => _at = i),
              destinations: [for (final s in sections) NavigationDestination(icon: Icon(s.icon), label: s.title)],
            )
          : null,
    );
  }
}
