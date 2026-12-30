import 'dart:async';

import 'package:caney/shell.dart' show DeferredPart, DeferredView, SelectableTextArea;
import 'package:flutter/scheduler.dart';
import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../layout_store.dart';
import '../player/progress.dart' show placesKept;
import '../routes.dart';
import '../shell/scaffold_shell.dart';
import '../strings.dart';
import 'item.dart' show OpenItem;
import '../views/card.dart';
import '../views/facets.dart';
import '../views/failed.dart';
import '../views/graph.dart';
import '../views/hiding.dart';
import '../views/list.dart';
import '../views/map.dart' deferred as map;
import '../views/timeline.dart';

final DeferredPart _mapPart = DeferredPart(map.loadLibrary);

/// The node's content types (`GET /api/v1/types`); none when it does not describe them, so cards are square and lists
/// show titles. A refusal of the token is passed on. [missed] is told when the node could not be asked, or could not
/// answer just then, so that it may be asked again.
Future<Catalog> describedTypes(AreytoApi api, {VoidCallback? missed}) async {
  try {
    return await api.catalog();
  } on ApiRefusal catch (e) {
    if (e.unauthorized) rethrow;
    if (e.status == 0 || e.status == 429 || e.status >= 500) missed?.call();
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
/// While nothing is filtered it browses the top of the catalog. The next page loads as the end comes near. Only the
/// answer to what it shows now is taken; one that does not come is said so, with a way to ask again. What it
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
  /// Completed to give up the first page being read, when another is asked or the section goes.
  Completer<void> _reading = Completer();

  /// Completed to give up the next page being read: it follows what is shown of one question.
  Completer<void> _next = Completer();

  /// Counts what was drawn, for the filter sheet, which is not drawn with the section.
  final ValueNotifier<int> _drawn = ValueNotifier(0);

  @override
  void shownAgain() => _load(keep: true);

  @override
  void setState(VoidCallback change) {
    super.setState(change);
    // While a frame is built the sheet cannot be marked to build again; it is told after.
    if (SchedulerBinding.instance.schedulerPhase == SchedulerPhase.persistentCallbacks) {
      WidgetsBinding.instance.addPostFrameCallback((_) {
        if (mounted) _drawn.value++;
      });
    } else {
      _drawn.value++;
    }
  }

  @override
  void dispose() {
    _places.cancel();
    _reading.complete();
    _next.complete();
    _drawn.dispose();
    super.dispose();
  }

  late StreamSubscription<(String, UserState)> _places;

  /// The places kept since the last reading began, which its pages may have been read before.
  final Map<String, UserState> _told = {};

  /// Whether an item was changed here since the pages were read: they are read again, though the first looks the same.
  bool _stale = false;

  /// The item opened last, whose own page may have changed it, until the list was read after.
  String? _opened;

  Catalog? _catalog;
  ItemsPage? _page;

  /// How many the node last said there are. A next page may say fewer than [_page] did: asking past them would not
  /// end.
  int _total = 0;
  List<Item> _items = const [];

  /// The query [_page] answers, and the last one asked.
  String? _answered;
  String? _asked;

  /// Whether a first page is on its way.
  bool _asking = false;

  /// Why the first page asked last did not come.
  ApiRefusal? _error;

  /// Whether what is shown answers another question than one that failed since.
  bool _unanswered = false;

  bool _loadingMore = false;

  /// Why the next page did not come; it is asked again when the person says so.
  ApiRefusal? _moreError;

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

  static const String _panelKey = 'filters';

  bool get _panelShown => widget.layout.read(_panelKey) == 'shown';

  void _togglePanel() => setState(() => widget.layout.write(_panelKey, _panelShown ? 'hidden' : 'shown'));

  /// Asks for the next page when the end of what is loaded comes near.
  bool _scrolled(ScrollNotification n) {
    if (n.metrics.axis == Axis.vertical &&
        n.metrics.extentAfter < 800 &&
        _answered == _query &&
        _items.length < _total &&
        _moreError == null) {
      _more();
    }
    return false;
  }

  @override
  void initState() {
    super.initState();
    _places = placesKept(widget.api).listen(_placed);
    _load();
  }

  void _placed((String, UserState) kept) {
    final (ref, state) = kept;
    _told[ref] = state;
    final at = _items.indexWhere((i) => i.ref == ref);
    if (at >= 0) setState(() => _items = [..._items]..[at] = _items[at].listed(state: state));
  }

  @override
  void didUpdateWidget(LibrarySection old) {
    super.didUpdateWidget(old);
    if (old.api != widget.api) {
      _places.cancel();
      _places = placesKept(widget.api).listen(_placed);
    }
    // Types that came late are taken as they are: the items shown need not be read again.
    if (old.types != widget.types) {
      widget.types?.then((c) {
        if (mounted) setState(() => _catalog = c);
      }, onError: (Object _) {});
    }
    if (widget.list != old.list && widget.list != _list) {
      setState(() => _list = widget.list);
      _load();
    } else if (old.query != widget.query || old.api != widget.api) {
      _load();
    }
  }

  Future<void> _open(Item item, {List<Item>? among}) async {
    _opened = item.ref;
    await widget.onOpen?.call(item, among: among ?? _sort.apply(_items));
    if (mounted) _load(keep: true);
  }

  /// Whether [page], a first page, and its total are as what is shown begins.
  bool _startsAs(ItemsPage page) =>
      page.total == _page?.total &&
      page.items.length <= _items.length &&
      Iterable<int>.generate(page.items.length).every((i) => page.items[i].ref == _items[i].ref);

  /// Reads the first page of what is shown now; a reading still on its way is given up. With [keep], so that a return
  /// from an item keeps the place, the pages loaded after it stay while the first and the total are as shown, that item
  /// alone read again among them, and are read again when they are not.
  Future<void> _load({bool keep = false}) async {
    final query = _query;
    _reading.complete();
    final reading = _reading = Completer();
    if (!keep || query != _asked) _dropNext();
    _asked = query;
    _told.clear();
    setState(() {
      _asking = true;
      _error = null;
    });
    try {
      final catalog = _catalog ?? await (widget.types ?? describedTypes(widget.api));
      if (!mounted || reading != _reading) return;
      _catalog = catalog;
      final page = await widget.api.items(query: query, counts: true, cancel: reading.future);
      if (!mounted || reading != _reading) return;
      final back = keep && query == _answered;
      var same = back && !_stale && _startsAs(page);
      var items = page.items;
      final opened = _items.indexWhere((i) => i.ref == _opened);
      Item? changed;
      if (same && opened >= items.length) {
        final there = await widget.api.items(query: query, offset: opened, limit: 1, cancel: reading.future);
        if (!mounted || reading != _reading) return;
        changed = there.items.firstOrNull;
        same = changed?.ref == _opened;
      }
      // Where the list moved, later pages kept as they were could repeat an item or miss one. The next page may be
      // asked meanwhile, so this reads until it covers that too.
      while (back && !same && items.length < _items.length && items.length < page.total) {
        final next = await widget.api.items(query: query, offset: items.length, cancel: reading.future);
        if (!mounted || reading != _reading) return;
        if (next.items.isEmpty) break;
        items = [...items, ...next.items];
      }
      // A next page still on its way follows what was shown: where that changed, it is asked again.
      final awaited = !same && _loadingMore;
      if (same) {
        items = [...items, ..._items.skip(items.length)];
        if (changed != null) items[opened] = changed;
      } else {
        _dropNext();
      }
      _stale = false;
      _opened = null;
      setState(() {
        _page = page;
        _total = page.total;
        _items = [
          for (final i in items)
            if (_told[i.ref] case final UserState state) i.listed(state: state) else i,
        ];
        _answered = query;
        _asking = false;
        _unanswered = false;
        _moreError = null;
      });
      if (awaited && _items.length < _total) unawaited(_more());
    } on ApiRefusal catch (e) {
      if (!mounted || reading != _reading) return;
      setState(() {
        _asking = false;
        _error = e;
        _unanswered = _answered != query;
      });
    }
  }

  /// Gives up the next page, and forgets that one failed.
  void _dropNext() {
    _next.complete();
    _next = Completer();
    _loadingMore = false;
    _moreError = null;
  }

  Future<void> _more() async {
    final query = _answered;
    if (_loadingMore || query == null) return;
    final next = _next;
    setState(() {
      _loadingMore = true;
      _moreError = null;
    });
    try {
      final page = await widget.api.items(query: query, offset: _items.length, cancel: next.future);
      if (!mounted || next != _next) return;
      setState(() {
        _items = [..._items, ...page.items];
        _total = page.items.isEmpty ? _items.length : page.total;
        _loadingMore = false;
      });
    } on ApiRefusal catch (e) {
      if (!mounted || next != _next) return;
      setState(() {
        _moreError = e;
        _loadingMore = false;
      });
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

  /// An item's menu: hiding it, or showing it again, for the person or everyone; what is loaded is read again after.
  void _menu(Item item, Offset at) => showItemMenu(
    context,
    widget.api,
    item,
    at,
    forEveryone: true,
    onChanged: (_, _) {
      _stale = true;
      _load(keep: true);
    },
  );

  /// The facets a page can be sorted by: those its kinds show as list columns.
  List<String> _sortable(Catalog catalog) => listColumns(_items, catalog);

  Widget _panel() {
    final catalog = _catalog ?? const Catalog([]);
    return _SortAndFilter(
      catalog: catalog,
      counts: _page?.counts ?? const [],
      asking: _asking && _answered != _query,
      picked: _picked.toSet(),
      sortable: _sortable(catalog),
      sort: _sort,
      showHidden: _showHidden,
      onShowHidden: _setShowHidden,
      onSort: (s) => _change(_list.copyWith(sort: () => s.by, descending: !s.ascending), read: false),
      onPick: _pick,
      onClear: _clear,
    );
  }

  Future<void> _sheet() => showModalBottomSheet<void>(
    context: context,
    useRootNavigator: true,
    isScrollControlled: true,
    useSafeArea: true,
    builder: (sheet) => DraggableScrollableSheet(
      expand: false,
      initialChildSize: 0.6,
      maxChildSize: 0.92,
      builder: (context, scroll) => ListenableBuilder(
        listenable: _drawn,
        builder: (context, _) => PrimaryScrollController(
          controller: scroll,
          child: SelectableTextArea(child: _panel()),
        ),
      ),
    ),
  );

  @override
  Widget build(BuildContext context) {
    final page = _page;
    final catalog = _catalog;
    final error = _error;
    final top = MediaQuery.paddingOf(context).top;
    final layout = LayoutClass.at(context);
    // Until the node has said which views apply, the one that will be asked for stands alone.
    final views = page?.views ?? [_list.view ?? widget.layout.read(_layoutKey) ?? 'card'];
    final view = _view(views);
    final wide = layout == LayoutClass.expanded;
    // The panel holds Show hidden whatever else it holds.
    final side = wide && _panelShown;
    final theme = Theme.of(context);
    // Cards and rows of another question are not shown for one that failed.
    final failed = error != null && (page == null || (_unanswered && (view == 'card' || view == 'list')));
    final header = Padding(
      padding: EdgeInsets.fromLTRB(16, top + 8, 8, 4),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        children: [
          if (widget.title != null)
            Text(widget.title!, style: theme.textTheme.headlineMedium, maxLines: 1, overflow: TextOverflow.ellipsis),
          // The count at one end and the controls at the other; where both do not fit a line, as with large text, the
          // controls go below, and on to as many lines as they need.
          SizedBox(
            width: double.infinity,
            child: Wrap(
              alignment: WrapAlignment.spaceBetween,
              crossAxisAlignment: WrapCrossAlignment.center,
              spacing: 12,
              children: [
                Text(
                  page == null || failed || _unanswered ? '' : strings.itemsShown(_items.length, page.total),
                  style: theme.textTheme.bodyMedium?.copyWith(color: theme.colorScheme.onSurfaceVariant),
                ),
                Wrap(
                  crossAxisAlignment: WrapCrossAlignment.center,
                  children: [
                    if (layout == LayoutClass.compact && (views.length > 1 || page == null))
                      PopupMenuButton<String>(
                        useRootNavigator: true,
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
                              Flexible(child: Text(strings.viewName(view), overflow: TextOverflow.ellipsis)),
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
                    IconButton(
                      key: const ValueKey('sort-filter'),
                      tooltip: wide ? (side ? strings.hideFilters : strings.showFilters) : strings.sortAndFilter,
                      isSelected: side,
                      icon: Badge(
                        isLabelVisible: _picked.isNotEmpty || _showHidden,
                        label: Text('${_picked.length + (_showHidden ? 1 : 0)}'),
                        child: const Icon(Icons.tune),
                      ),
                      onPressed: wide ? _togglePanel : _sheet,
                    ),
                  ],
                ),
              ],
            ),
          ),
        ],
      ),
    );
    final moreError = _moreError;
    final Widget? more = page == null || _items.length >= page.total
        ? null
        : moreError != null
        ? FailedLine(words: '${strings.moreFailed} ${failureWords(moreError)}', onRetry: _more)
        : const Padding(
            key: ValueKey('loading-more'),
            padding: EdgeInsets.all(16),
            child: Center(child: SizedBox.square(dimension: 28, child: CircularProgressIndicator(strokeWidth: 3))),
          );
    final Widget content = failed
        ? LoadFailed(error: error, onRetry: _load)
        : page == null || catalog == null || (_asking && _unanswered)
        ? const CardGridSkeleton()
        : NotificationListener<ScrollNotification>(
            onNotification: _scrolled,
            child: _viewOf(view, _sort.apply(_items), catalog, more),
          );
    final body = Column(
      children: [
        header,
        if (error != null && !failed)
          FailedLine(words: '${strings.notReadAgain} ${failureWords(error)}', onRetry: () => _load(keep: true)),
        // Keyed, so that what comes and goes above it does not build it anew.
        Expanded(key: const ValueKey('section-content'), child: content),
      ],
    );
    return Row(
      crossAxisAlignment: CrossAxisAlignment.stretch,
      children: [
        // In the same place with the panel and without, so the panel does not build the view anew.
        Expanded(key: const ValueKey('section-body'), child: body),
        if (side) ...[
          const VerticalDivider(width: 1),
          SizedBox(
            width: 280,
            child: Padding(
              padding: EdgeInsets.only(top: top),
              child: _panel(),
            ),
          ),
        ],
      ],
    );
  }

  Widget _viewOf(String view, List<Item> items, Catalog catalog, Widget? more) => switch (view) {
    'list' => ItemListView(
      items: items,
      catalog: catalog,
      api: widget.api,
      onOpen: _open,
      onMenu: _menu,
      footer: _moreError == null ? null : more,
      question: _answered,
    ),
    'map' => DeferredView(
      part: _mapPart,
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
    _ => CardView(
      items: items,
      catalog: catalog,
      api: widget.api,
      onOpen: _open,
      onMenu: _menu,
      footer: more,
      question: _answered,
    ),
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
    this.asking = false,
  });

  /// Whether the counts are of a question before the one on its way.
  final bool asking;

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
    final panel = CustomScrollView(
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
    return Stack(
      fit: StackFit.expand,
      children: [
        panel,
        if (asking)
          const Align(
            alignment: Alignment.topCenter,
            child: LinearProgressIndicator(key: ValueKey('filters-asking')),
          ),
      ],
    );
  }
}
