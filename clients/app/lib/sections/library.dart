import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../layout_store.dart';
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

/// A section of the catalog: its items in whichever of the views the node says apply, the result's facet filters
/// beside them, and a search box. The view chosen is kept in the [LayoutStore] under `view:<section>`.
class LibrarySection extends StatefulWidget {
  const LibrarySection({
    super.key,
    required this.api,
    required this.layout,
    required this.section,
    this.query = '',
    this.types,
    this.onOpen,
  });

  final AreytoApi api;
  final LayoutStore layout;

  /// The section's id, naming its layout choices.
  final String section;

  /// The section's own query, in the text form; filters and the search add to it.
  final String query;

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
  Object? _error;
  final List<String> _picked = [];
  String _search = '';

  String get _layoutKey => 'view:${widget.section}';

  String get _query => [widget.query, _search, ..._picked].where((t) => t.trim().isNotEmpty).join(' ');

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
        _error = null;
      });
    } on ApiRefusal catch (e) {
      if (mounted) setState(() => _error = e);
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

  @override
  Widget build(BuildContext context) {
    final page = _page;
    final catalog = _catalog;
    if (_error != null) return Center(child: Text('$_error'));
    if (page == null || catalog == null) return Center(child: Text(strings.loading));
    final views = page.views;
    final view = _view(views);
    final body = Column(
      children: [
        Padding(
          padding: const EdgeInsets.fromLTRB(12, 8, 12, 4),
          child: Row(
            children: [
              Expanded(
                child: TextField(
                  decoration: InputDecoration(
                    isDense: true,
                    prefixIcon: const Icon(Icons.search),
                    hintText: strings.search,
                  ),
                  onSubmitted: (text) {
                    _search = text;
                    _load();
                  },
                ),
              ),
              const SizedBox(width: 12),
              Text(strings.itemsShown(page.items.length, page.total)),
              const SizedBox(width: 12),
              Wrap(
                spacing: 4,
                children: [
                  for (final v in views)
                    ChoiceChip(
                      key: ValueKey('view-tab:$v'),
                      label: Text(strings.viewName(v)),
                      selected: v == view,
                      onSelected: (_) => _choose(v),
                    ),
                ],
              ),
            ],
          ),
        ),
        Expanded(child: _viewOf(view, page, catalog)),
      ],
    );
    if (page.counts.isEmpty && _picked.isEmpty) return body;
    return Row(
      children: [
        SizedBox(
          width: 220,
          child: FacetFilters(
            counts: page.counts,
            catalog: catalog,
            onPick: _pick,
            picked: _picked.toSet(),
            onClear: () {
              setState(_picked.clear);
              _load();
            },
          ),
        ),
        const VerticalDivider(width: 1),
        Expanded(child: body),
      ],
    );
  }

  Widget _viewOf(String view, ItemsPage page, Catalog catalog) => switch (view) {
    'list' => ItemListView(items: page.items, catalog: catalog, api: widget.api, onOpen: _open),
    'map' => MapView(api: widget.api, query: _query),
    'timeline' => TimelineView(api: widget.api, query: _query),
    'graph' => GraphView(api: widget.api, query: _query),
    _ => CardView(items: page.items, catalog: catalog, onOpen: _open, headers: widget.api.headers),
  };
}
