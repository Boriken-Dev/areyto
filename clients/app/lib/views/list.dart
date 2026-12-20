import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../strings.dart';
import 'icon.dart';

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

/// The items as rows: the title, then the columns their kinds name, values from each item's facets; sortable.
class ItemListView extends StatefulWidget {
  const ItemListView({super.key, required this.items, required this.catalog, required this.api, this.onOpen});

  final List<Item> items;
  final Catalog catalog;
  final AreytoApi api;
  final ValueChanged<Item>? onOpen;

  @override
  State<ItemListView> createState() => _ItemListViewState();
}

class _ItemListViewState extends State<ItemListView> {
  final Map<String, ItemDetail> _details = {};
  String? _sortBy;
  bool _ascending = true;

  @override
  void initState() {
    super.initState();
    _load();
  }

  @override
  void didUpdateWidget(ItemListView old) {
    super.didUpdateWidget(old);
    if (old.items != widget.items) _load();
  }

  Future<void> _load() async {
    for (final item in widget.items) {
      if (_details.containsKey(item.ref)) continue;
      try {
        final detail = await widget.api.item(item.ref);
        if (mounted) setState(() => _details[item.ref] = detail);
      } on ApiRefusal {
        // A row whose values cannot be read shows its title alone.
      }
    }
  }

  String _cell(Item item, String column) => _details[item.ref]?.valueOf(column) ?? '';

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
          child: ListView.builder(
            itemCount: rows.length,
            itemBuilder: (context, i) {
              final item = rows[i];
              return InkWell(
                key: ValueKey('list-row:${item.ref}'),
                onTap: widget.onOpen == null ? null : () => widget.onOpen!(item),
                child: Padding(
                  padding: const EdgeInsets.symmetric(horizontal: 12, vertical: 6),
                  child: Row(
                    children: [
                      SizedBox(
                        width: 40,
                        child: ItemIcon(icon: item.icon, size: 20, headers: widget.api.headers),
                      ),
                      Expanded(child: Text(item.title ?? strings.untitled, overflow: TextOverflow.ellipsis)),
                      for (final c in columns) Expanded(child: Text(_cell(item, c), overflow: TextOverflow.ellipsis)),
                    ],
                  ),
                ),
              );
            },
          ),
        ),
      ],
    );
  }
}
