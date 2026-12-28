import 'dart:async';

import 'package:caney/shell.dart' show SelectableTextArea;
import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../deferred.dart';
import '../layout_store.dart';
import '../routes.dart';
import '../shell/scaffold_shell.dart';
import '../strings.dart';
import 'item.dart' show OpenItem;
import '../views/card.dart';
import '../views/facets.dart';
import '../views/graph.dart';
import '../views/hiding.dart';
import '../views/list.dart';
import '../views/map.dart' deferred as map;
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

/// The query that leaves out what is inside something else (what a series or a stack holds): the top of the
/// catalog, which a section browses while nothing is searched or filtered.
const String topOfCatalog = '-parent:exists';

/// The term that lists what is out of view too: what the node hid for everyone and what the person hid.
const String showHiddenTerm = 'visibility:any';

/// A section of the catalog: its items in whichever of the views the node says apply, sorted and filtered by the
/// result's facets (in a sheet on a narrow window, a panel beside a wide one that the same button shows and hides).
/// While nothing is filtered it browses the top of the catalog. The next page loads as the end comes near. What it
/// shows (the view, the terms picked, the order, whether hidden items are listed, text) is a [ListState], given and
/// told back so the page's address holds it; the view chosen is also kept in the [LayoutStore] under
/// `view:<section>`, for a section opened with none, and whether the panel shows under `filters`.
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
    this.list = ListState.none,
    this.onList,
  });

  final AreytoApi api;
  final LayoutStore layout;

  /// What it shows, as the address says; a change from outside (back, forward, an address typed) is shown.
  final ListState list;

  /// Told of each change the person makes to what it shows.
  final ValueChanged<ListState>? onList;

  /// The section's id, naming its layout choices.
  final String section;

  /// The section's own query, in the text form; filters add to it.
  final String query;

  /// What the section is called, shown over its items.
  final String? title;

  /// The node's content types as the session holds them; asked of the node when unset.
  final Future<Catalog>? types;

  /// Opens an item among those loaded; the section reads its first page again when what this answers completes (the
  /// person's state of the item may have moved).
  final OpenItem? onOpen;

  @override
  State<LibrarySection> createState() => _LibrarySectionState();
}

class _LibrarySectionState extends State<LibrarySection> with ShownAgain {
  /// Completed when the section goes, to drop what it still waits for.
  final Completer<void> _gone = Completer();

  @override
  void shownAgain() => _load(keep: true);

  @override
  void dispose() {
    _gone.complete();
    super.dispose();
  }

  Catalog? _catalog;
  ItemsPage? _page;
  List<Item> _items = const [];
  Object? _error;
  bool _loadingMore = false;

  /// What it shows now.
  late ListState _list = widget.list;

  List<String> get _picked => _list.picked;
  SortOrder get _sort => SortOrder(_list.sort, ascending: !_list.descending);

  /// Whether items out of view are listed too, marked.
  bool get _showHidden => _list.hidden;

  /// Shows [list], tells it back and, unless only the order or the view changed, reads the first page again.
  void _change(ListState list, {bool read = true}) {
    setState(() => _list = list);
    widget.onList?.call(list);
    if (read) _load();
  }

  String get _layoutKey => 'view:${widget.section}';

  String get _query => [
    widget.query,
    ..._picked,
    if (_picked.isEmpty && _list.text.trim().isEmpty) topOfCatalog,
    if (_showHidden) showHiddenTerm,
    _list.text,
  ].where((t) => t.trim().isNotEmpty).join(' ');

  /// Whether a failed next page waits for the next scroll to be asked again.
  bool _moreFailed = false;

  static const String _panelKey = 'filters';

  bool get _panelShown => widget.layout.read(_panelKey) == 'shown';

  void _togglePanel() => setState(() => widget.layout.write(_panelKey, _panelShown ? 'hidden' : 'shown'));

  /// Asks for the next page when the end of what is loaded comes near.
  bool _scrolled(ScrollNotification n) {
    final page = _page;
    if (n.metrics.axis == Axis.vertical &&
        n.metrics.extentAfter < 800 &&
        page != null &&
        _items.length < page.total &&
        !_moreFailed) {
      _more();
    }
    if (n is ScrollEndNotification) _moreFailed = false;
    return false;
  }

  @override
  void initState() {
    super.initState();
    _load();
  }

  @override
  void didUpdateWidget(LibrarySection old) {
    super.didUpdateWidget(old);
    if (widget.list != old.list && widget.list != _list) {
      setState(() => _list = widget.list);
      _load();
    } else if (old.query != widget.query || old.api != widget.api) {
      _load();
    }
  }

  Future<void> _open(Item item, {List<Item>? among}) async {
    await widget.onOpen?.call(item, among: among ?? _sort.apply(_items));
    if (mounted) _load(keep: true);
  }

  /// Reads the first page; with [keep], the pages loaded after it stay, so a return from an item keeps the place.
  Future<void> _load({bool keep = false}) async {
    try {
      final catalog = _catalog ?? await (widget.types ?? describedTypes(widget.api));
      final page = await widget.api.items(query: _query, counts: true, cancel: _gone.future);
      if (!mounted) return;
      setState(() {
        _catalog = catalog;
        _page = page;
        _items = keep ? [...page.items, ..._items.skip(page.items.length)] : page.items;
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
      final next = await widget.api.items(query: _query, offset: _items.length, cancel: _gone.future);
      if (mounted) setState(() => _items = [..._items, ...next.items]);
    } on ApiRefusal {
      _moreFailed = true;
      if (mounted) ScaffoldMessenger.maybeOf(context)?.showSnackBar(SnackBar(content: Text(strings.moreFailed)));
    } finally {
      if (mounted) setState(() => _loadingMore = false);
    }
  }

  String _view(List<String> views) {
    final asked = _list.view;
    if (asked != null && views.contains(asked)) return asked;
    final kept = widget.layout.read(_layoutKey);
    if (kept != null && views.contains(kept)) return kept;
    if (views.contains('card')) return 'card';
    return views.isEmpty ? 'list' : views.first;
  }

  void _choose(String view) {
    widget.layout.write(_layoutKey, view);
    _change(_list.copyWith(view: view), read: false);
  }

  void _pick(String term) => _change(
    _list.copyWith(picked: _picked.contains(term) ? [..._picked.where((t) => t != term)] : [..._picked, term]),
  );

  void _clear() => _change(_list.copyWith(picked: const []));

  void _setShowHidden(bool show) => _change(_list.copyWith(hidden: show));

  /// An item's menu: hiding it, or showing it again, for the person or everyone; the page is read again after.
  void _menu(Item item, Offset at) =>
      showItemMenu(context, widget.api, item, at, forEveryone: true, onChanged: (_, _) => _load(keep: true));

  /// The facets a page can be sorted by: those its kinds show as list columns.
  List<String> _sortable(Catalog catalog) => listColumns(_items, catalog);

  Widget _panel(Catalog catalog, ItemsPage page, {VoidCallback? onChanged}) => _SortAndFilter(
    catalog: catalog,
    counts: page.counts,
    picked: _picked.toSet(),
    sortable: _sortable(catalog),
    sort: _sort,
    showHidden: _showHidden,
    onShowHidden: (show) {
      _setShowHidden(show);
      onChanged?.call();
    },
    onSort: (s) {
      _change(_list.copyWith(sort: () => s.by, descending: !s.ascending), read: false);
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
          child: SelectableTextArea(child: _panel(catalog, _page!, onChanged: () => again(() {}))),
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
    // The panel holds Show hidden whatever else it holds.
    const hasPanel = true;
    final wide = layout == LayoutClass.expanded;
    final side = wide && hasPanel && _panelShown;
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
              if (hasPanel)
                IconButton(
                  key: const ValueKey('sort-filter'),
                  tooltip: wide ? (side ? strings.hideFilters : strings.showFilters) : strings.sortAndFilter,
                  isSelected: side,
                  icon: Badge(
                    isLabelVisible: _picked.isNotEmpty || _showHidden,
                    label: Text('${_picked.length + (_showHidden ? 1 : 0)}'),
                    child: const Icon(Icons.tune),
                  ),
                  onPressed: wide ? _togglePanel : () => _sheet(catalog),
                ),
            ],
          ),
        ],
      ),
    );
    final items = _sort.apply(_items);
    final more = _items.length < page.total
        ? const Padding(
            key: ValueKey('loading-more'),
            padding: EdgeInsets.all(16),
            child: Center(child: SizedBox.square(dimension: 28, child: CircularProgressIndicator(strokeWidth: 3))),
          )
        : null;
    final body = Column(
      children: [
        header,
        Expanded(
          child: NotificationListener<ScrollNotification>(
            onNotification: _scrolled,
            child: _viewOf(view, items, catalog, more),
          ),
        ),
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
    'list' => ItemListView(items: items, catalog: catalog, api: widget.api, onOpen: _open, onMenu: _menu),
    'map' => DeferredView(
      name: 'map',
      load: map.loadLibrary,
      builder: (_) => map.MapView(
        api: widget.api,
        query: _query,
        catalog: catalog,
        onOpen: (item, among) => _open(item, among: among),
        onMenu: _menu,
      ),
    ),
    'timeline' => TimelineView(api: widget.api, query: _query),
    'graph' => GraphView(api: widget.api, query: _query),
    _ => CardView(items: items, catalog: catalog, api: widget.api, onOpen: _open, onMenu: _menu, footer: more),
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
    required this.showHidden,
    required this.onShowHidden,
    required this.onSort,
    required this.onPick,
    required this.onClear,
  });

  /// Whether items out of view are listed, marked.
  final bool showHidden;
  final ValueChanged<bool> onShowHidden;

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
              ],
            ),
          ),
        ),
        if (counts.isNotEmpty || picked.isNotEmpty)
          SliverToBoxAdapter(
            child: FacetFilters(counts: counts, catalog: catalog, onPick: onPick, picked: picked, onClear: onClear),
          ),
        SliverPadding(
          padding: const EdgeInsets.fromLTRB(16, 0, 16, 8),
          sliver: SliverToBoxAdapter(
            child: SwitchListTile(
              key: const ValueKey('show-hidden'),
              contentPadding: EdgeInsets.zero,
              secondary: const Icon(Icons.visibility_off_outlined),
              title: Text(strings.showHidden),
              value: showHidden,
              onChanged: onShowHidden,
            ),
          ),
        ),
      ],
    );
  }
}
