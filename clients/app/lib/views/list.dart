import 'package:flutter/services.dart';
import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import 'link.dart';
import '../strings.dart';
import 'card.dart' show ItemMenuAt;
import 'hiding.dart';
import 'icon.dart';
import 'kept_rows.dart';

/// The columns a set of items shows: every list column their kinds name, in the order first named.
List<String> listColumns(List<Item> items, Catalog catalog) {
  final columns = <String>[];
  for (final item in items) {
    for (final c in catalog.kindOf(item)?.listColumns ?? const <String>[]) {
      if (!columns.contains(c)) columns.add(c);
    }
  }
  return columns;
}

/// The items as rows: the title, then the columns their kinds name, with the values the page listed each item with;
/// sortable. One out of the person's view is marked hidden; a long press or a secondary click opens its menu.
class ItemListView extends StatefulWidget {
  const ItemListView({
    super.key,
    required this.items,
    required this.catalog,
    required this.api,
    this.onOpen,
    this.onMenu,
    this.footer,
    this.question,
  });

  final List<Item> items;
  final Catalog catalog;
  final AreytoApi api;
  final ValueChanged<Item>? onOpen;
  final ItemMenuAt? onMenu;

  /// What follows the last row.
  final Widget? footer;

  /// What [items] answer: another one is shown from the top.
  final Object? question;

  @override
  State<ItemListView> createState() => _ItemListViewState();
}

class _ItemListViewState extends State<ItemListView> {
  String? _sortBy;
  bool _ascending = true;

  String _cell(Item item, String column) => widget.catalog.shownOf(column, item.values);

  List<Item> get _sorted {
    final by = _sortBy;
    if (by == null) return widget.items;
    String key(Item i) => by.isEmpty ? (i.title ?? '') : _cell(i, by);
    final sorted = [...widget.items]..sort((a, b) => key(a).compareTo(key(b)));
    return _ascending ? sorted : sorted.reversed.toList();
  }

  void _sort(String column) => setState(() {
    if (_sortBy == column) {
      _ascending = !_ascending;
    } else {
      _sortBy = column;
      _ascending = true;
    }
  });

  @override
  Widget build(BuildContext context) {
    if (widget.items.isEmpty) return Center(child: Text(strings.empty));
    final columns = listColumns(widget.items, widget.catalog);
    final theme = Theme.of(context);
    Widget header(String column, String title) => Expanded(
      child: InkWell(
        onTap: () => _sort(column),
        child: Padding(
          padding: const EdgeInsets.symmetric(vertical: 8),
          child: Row(
            children: [
              Flexible(
                child: Text(title, style: theme.textTheme.labelLarge, overflow: TextOverflow.ellipsis),
              ),
              if (_sortBy == column) Icon(_ascending ? Icons.arrow_upward : Icons.arrow_downward, size: 14),
            ],
          ),
        ),
      ),
    );
    final rows = _sorted;
    return Column(
      children: [
        Padding(
          padding: const EdgeInsets.symmetric(horizontal: 12),
          child: Row(
            children: [
              const SizedBox(width: 40),
              header('', strings.title),
              for (final c in columns) header(c, widget.catalog.facetTitle(c)),
            ],
          ),
        ),
        const Divider(height: 1),
        Expanded(
          child: LayoutBuilder(
            builder: (context, box) => KeptRows(
              ids: [for (final item in rows) item.ref],
              starts: [for (var i = 0; i < rows.length; i++) i],
              shape: (box.maxWidth, MediaQuery.textScalerOf(context)),
              height: box.maxHeight,
              question: widget.question,
              padding: EdgeInsets.only(
                top: MediaQuery.paddingOf(context).top,
                bottom: MediaQuery.paddingOf(context).bottom,
              ),
              footer: widget.footer,
              row: (context, i) {
                final item = rows[i];
                final menu = widget.onMenu;
                // The keyboard opens a row's menu, at the row's corner, as a long press does.
                return Builder(
                  builder: (row) {
                    void menuHere() {
                      final box = row.findRenderObject();
                      menu?.call(item, box is RenderBox ? box.localToGlobal(Offset.zero) : Offset.zero);
                    }

                    return CallbackShortcuts(
                      bindings: {
                        if (menu != null) const SingleActivator(LogicalKeyboardKey.contextMenu): menuHere,
                        if (menu != null) const SingleActivator(LogicalKeyboardKey.f10, shift: true): menuHere,
                      },
                      child: InkWell(
                        key: ValueKey('list-row:${item.ref}'),
                        onTap: widget.onOpen == null ? null : () => widget.onOpen!(item),
                        onSecondaryTapUp: menu == null ? null : (d) => menu(item, d.globalPosition),
                        onLongPress: menu == null ? null : menuHere,
                        child: GestureDetector(
                          onTertiaryTapUp: widget.onOpen == null ? null : apartTap(context, item),
                          child: Padding(
                            padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 6),
                            child: Row(
                              children: [
                                SizedBox(
                                  width: 40,
                                  child: ItemIcon(icon: item.icon, size: 20, headers: widget.api.headers),
                                ),
                                Expanded(
                                  child: Row(
                                    children: [
                                      Flexible(
                                        child: Text(item.title ?? strings.untitled, overflow: TextOverflow.ellipsis),
                                      ),
                                      if (item.outOfSight) ...[
                                        const SizedBox(width: 6),
                                        HiddenMark(key: ValueKey('list-hidden:${item.ref}')),
                                      ],
                                    ],
                                  ),
                                ),
                                for (final c in columns)
                                  Expanded(child: Text(_cell(item, c), overflow: TextOverflow.ellipsis)),
                              ],
                            ),
                          ),
                        ),
                      ),
                    );
                  },
                );
              },
            ),
          ),
        ),
      ],
    );
  }
}
