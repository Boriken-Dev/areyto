import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../layout_store.dart';
import '../shell/scaffold_shell.dart';
import '../strings.dart';
import '../views/card.dart';
import '../views/facets.dart';
import '../views/graph.dart';
import '../views/list.dart';
import '../views/map.dart';
import '../views/timeline.dart';

/// The node's content types (`GET /api/v1/types`); none when it does not describe them, so cards are square and lists
/// show titles. A refusal of the token is passed on.
Future<Catalog> describedTypes(AreytoApi api) async {
  try {
    return await api.catalog();
  } on ApiRefusal catch (e) {
    if (e.unauthorized) rethrow;
    return const Catalog([]);
  }
}

/// The icon of each view a set can be seen in.
IconData viewIcon(String view) => switch (view) {
  'card' => Icons.grid_view_rounded,
  'list' => Icons.view_list_rounded,
  'map' => Icons.map_outlined,
  'timeline' => Icons.timeline,
  'graph' => Icons.hub_outlined,
  _ => Icons.view_module_outlined,
};

/// How a page's items are put in order here: by the title or a facet's shown value; `null` is the node's own order.
class SortOrder {
  const SortOrder(this.by, {this.ascending = true});

  /// `''` for the title, else a facet id; `null` for the node's order.
  final String? by;
  final bool ascending;

  List<Item> apply(List<Item> items) {
    final by = this.by;
    if (by == null) return items;
    String key(Item i) => (by.isEmpty ? (i.title ?? '') : i.valueOf(by)).toLowerCase();
    final sorted = [...items]..sort((a, b) => key(a).compareTo(key(b)));
    return ascending ? sorted : sorted.reversed.toList();
  }
}

/// A section of the catalog: its items in whichever of the views the node says apply, sorted and filtered by the
/// result's facets (in a sheet on a narrow window, a panel beside a wide one). The view chosen is kept in the
/// [LayoutStore] under `view:<section>`.
class LibrarySection extends StatefulWidget {
  const LibrarySection({
    super.key,
    required this.api,
    required this.layout,
    required this.section,
    this.query = '',
    this.title,
    this.types,
    this.onOpen,
  });

  final AreytoApi api;
  final LayoutStore layout;

  /// The section's id, naming its layout choices.
  final String section;

  /// The section's own query, in the text form; filters add to it.
  final String query;

  /// What the section is called, shown over its items.
  final String? title;

  /// The node's content types as the session holds them; asked of the node when unset.
  final Future<Catalog>? types;

  /// Opens an item; the section reads its page again when what this answers completes (the person's state of the
  /// item may have moved).
  final FutureOr<void> Function(Item item)? onOpen;

  @override
  State<LibrarySection> createState() => _LibrarySectionState();
}

class _LibrarySectionState extends State<LibrarySection> {
  Catalog? _catalog;
  ItemsPage? _page;
  List<Item> _items = const [];
  Object? _error;
  bool _loadingMore = false;
  final List<String> _picked = [];
  SortOrder _sort = const SortOrder(null);

  String get _layoutKey => 'view:${widget.section}';

  String get _query => [widget.query, ..._picked].where((t) => t.trim().isNotEmpty).join(' ');

  @override
  void initState() {
    super.initState();
    _load();
  }

  @override
  void didUpdateWidget(LibrarySection old) {
    super.didUpdateWidget(old);
    if (old.query != widget.query || old.api != widget.api) _load();
  }

  Future<void> _open(Item item) async {
    await widget.onOpen?.call(item);
    if (mounted) _load();
  }

  Future<void> _load() async {
    try {
      final catalog = _catalog ?? await (widget.types ?? describedTypes(widget.api));
      final page = await widget.api.items(query: _query);
      if (!mounted) return;
      setState(() {
        _catalog = catalog;
        _page = page;
        _items = page.items;
        _error = null;
      });
    } on ApiRefusal catch (e) {
      if (mounted) setState(() => _error = e);
    }
  }

  Future<void> _more() async {
    if (_loadingMore) return;
    setState(() => _loadingMore = true);
    try {
      final next = await widget.api.items(query: _query, offset: _items.length);
      if (mounted) setState(() => _items = [..._items, ...next.items]);
    } on ApiRefusal catch (e) {
      if (mounted) ScaffoldMessenger.maybeOf(context)?.showSnackBar(SnackBar(content: Text('$e')));
    } finally {
      if (mounted) setState(() => _loadingMore = false);
    }
  }

  String _view(List<String> views) {
    final kept = widget.layout.read(_layoutKey);
    if (kept != null && views.contains(kept)) return kept;
    if (views.contains('card')) return 'card';
    return views.isEmpty ? 'list' : views.first;
  }

  void _choose(String view) => setState(() => widget.layout.write(_layoutKey, view));

  void _pick(String term) {
    setState(() => _picked.contains(term) ? _picked.remove(term) : _picked.add(term));
    _load();
  }

  void _clear() {
    setState(_picked.clear);
    _load();
  }

  /// The facets a page can be sorted by: those its kinds show as list columns.
  List<String> _sortable(Catalog catalog) => listColumns(_items, catalog);

  Widget _panel(Catalog catalog, ItemsPage page, {VoidCallback? onChanged}) => _SortAndFilter(
    catalog: catalog,
    counts: page.counts,
    picked: _picked.toSet(),
    sortable: _sortable(catalog),
    sort: _sort,
    onSort: (s) {
      setState(() => _sort = s);
      onChanged?.call();
    },
    onPick: (t) {
      _pick(t);
      onChanged?.call();
    },
    onClear: () {
      _clear();
      onChanged?.call();
    },
  );

  Future<void> _sheet(Catalog catalog) => showModalBottomSheet<void>(
    context: context,
    isScrollControlled: true,
    useSafeArea: true,
    builder: (sheet) => DraggableScrollableSheet(
      expand: false,
      initialChildSize: 0.6,
      maxChildSize: 0.92,
      builder: (context, scroll) => StatefulBuilder(
        builder: (context, again) => PrimaryScrollController(
          controller: scroll,
          child: _panel(catalog, _page!, onChanged: () => again(() {})),
        ),
      ),
    ),
  );

  @override
  Widget build(BuildContext context) {
    final page = _page;
    final catalog = _catalog;
    final top = MediaQuery.paddingOf(context).top;
    if (_error != null && page == null) return Center(child: Text('$_error'));
    if (page == null || catalog == null) {
      return Padding(
        padding: EdgeInsets.only(top: top + 64),
        child: const CardGridSkeleton(),
      );
    }
    final layout = LayoutClass.at(context);
    final views = page.views;
    final view = _view(views);
    final hasPanel = page.counts.isNotEmpty || _picked.isNotEmpty || _sortable(catalog).isNotEmpty;
    final side = layout == LayoutClass.expanded && hasPanel;
    final theme = Theme.of(context);
    final header = Padding(
      padding: EdgeInsets.fromLTRB(16, top + 8, 8, 4),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (widget.title != null)
            Text(widget.title!, style: theme.textTheme.headlineMedium, maxLines: 1, overflow: TextOverflow.ellipsis),
          Row(
            children: [
              Text(
                strings.itemsShown(_items.length, page.total),
                style: theme.textTheme.bodyMedium?.copyWith(color: theme.colorScheme.onSurfaceVariant),
              ),
              const SizedBox(width: 12),
              const Spacer(),
              if (layout == LayoutClass.compact && views.length > 1)
                PopupMenuButton<String>(
                  key: const ValueKey('view-menu'),
                  tooltip: strings.view,
                  initialValue: view,
                  onSelected: _choose,
                  itemBuilder: (_) => [
                    for (final v in views)
                      PopupMenuItem(
                        key: ValueKey('view-tab:$v'),
                        value: v,
                        child: ListTile(leading: Icon(viewIcon(v)), title: Text(strings.viewName(v))),
                      ),
                  ],
                  child: Padding(
                    padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 12),
                    child: Row(
                      mainAxisSize: MainAxisSize.min,
                      children: [
                        Icon(viewIcon(view), size: 20),
                        const SizedBox(width: 6),
                        Text(strings.viewName(view)),
                        const Icon(Icons.arrow_drop_down),
                      ],
                    ),
                  ),
                )
              else
                for (final v in views)
                  Padding(
                    padding: const EdgeInsets.only(left: 6),
                    child: ChoiceChip(
                      key: ValueKey('view-tab:$v'),
                      avatar: Icon(viewIcon(v), size: 18),
                      showCheckmark: false,
                      label: Text(strings.viewName(v)),
                      selected: v == view,
                      onSelected: (_) => _choose(v),
                    ),
                  ),
              if (hasPanel && !side)
                IconButton(
                  key: const ValueKey('sort-filter'),
                  tooltip: strings.sortAndFilter,
                  icon: Badge(
                    isLabelVisible: _picked.isNotEmpty,
                    label: Text('${_picked.length}'),
                    child: const Icon(Icons.tune),
                  ),
                  onPressed: () => _sheet(catalog),
                ),
            ],
          ),
        ],
      ),
    );
    final items = _sort.apply(_items);
    final more = _items.length < page.total
        ? Center(
            child: Padding(
              padding: const EdgeInsets.all(12),
              child: _loadingMore
                  ? const SizedBox(height: 48)
                  : TextButton(onPressed: _more, child: Text(strings.moreOf(page.total - _items.length))),
            ),
          )
        : null;
    final body = Column(
      children: [
        header,
        Expanded(child: _viewOf(view, items, catalog, more)),
      ],
    );
    if (!side) return body;
    return Row(
      children: [
        Expanded(child: body),
        const VerticalDivider(width: 1),
        SizedBox(
          width: 280,
          child: Padding(
            padding: EdgeInsets.only(top: top),
            child: _panel(catalog, page),
          ),
        ),
      ],
    );
  }

  Widget _viewOf(String view, List<Item> items, Catalog catalog, Widget? more) => switch (view) {
    'list' => ItemListView(items: items, catalog: catalog, api: widget.api, onOpen: _open),
    'map' => MapView(api: widget.api, query: _query),
    'timeline' => TimelineView(api: widget.api, query: _query),
    'graph' => GraphView(api: widget.api, query: _query),
    _ => CardView(items: items, catalog: catalog, api: widget.api, onOpen: _open, footer: more),
  };
}

/// The sort order and the facet filters, as one panel.
class _SortAndFilter extends StatelessWidget {
  const _SortAndFilter({
    required this.catalog,
    required this.counts,
    required this.picked,
    required this.sortable,
    required this.sort,
    required this.onSort,
    required this.onPick,
    required this.onClear,
  });

  final Catalog catalog;
  final List<FacetCount> counts;
  final Set<String> picked;
  final List<String> sortable;
  final SortOrder sort;
  final ValueChanged<SortOrder> onSort;
  final ValueChanged<String> onPick;
  final VoidCallback onClear;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final choices = <(String?, String)>[
      (null, strings.sortNode),
      ('', strings.sortTitle),
      for (final f in sortable) (f, catalog.facetTitle(f)),
    ];
    return CustomScrollView(
      primary: true,
      slivers: [
        SliverPadding(
          padding: const EdgeInsets.fromLTRB(16, 8, 16, 0),
          sliver: SliverToBoxAdapter(
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                Text(strings.sort, style: theme.textTheme.titleMedium),
                const SizedBox(height: 8),
                Wrap(
                  spacing: 8,
                  runSpacing: 8,
                  children: [
                    for (final (by, title) in choices)
                      ChoiceChip(
                        key: ValueKey('sort:${by ?? '-'}'),
                        label: Text(
                          by == null || sort.by != by ? title : strings.sortBy(title, ascending: sort.ascending),
                        ),
                        selected: sort.by == by,
                        onSelected: (_) =>
                            onSort(SortOrder(by, ascending: sort.by == by && by != null ? !sort.ascending : true)),
                      ),
                  ],
                ),
                const SizedBox(height: 8),
              ],
            ),
          ),
        ),
        if (counts.isNotEmpty || picked.isNotEmpty)
          SliverToBoxAdapter(
            child: FacetFilters(counts: counts, catalog: catalog, onPick: onPick, picked: picked, onClear: onClear),
          ),
      ],
    );
  }
}
