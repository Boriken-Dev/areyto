import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../strings.dart';
import '../views/card.dart';
import '../views/failed.dart';

/// Search over the whole catalog: what is typed is the query's text, the results a grid of cards as it is typed.
class SearchPage extends StatefulWidget {
  const SearchPage({super.key, required this.api, required this.types, this.onOpen, this.text = '', this.onText});

  final AreytoApi api;
  final Future<Catalog> types;
  final FutureOr<void> Function(Item item)? onOpen;

  /// The text it opens with, as the address says.
  final String text;

  /// Told of the text as it is typed, for the address.
  final ValueChanged<String>? onText;

  @override
  State<SearchPage> createState() => _SearchPageState();
}

class _SearchPageState extends State<SearchPage> {
  late final TextEditingController _text = TextEditingController(text: widget.text);
  Timer? _typing;
  Catalog? _catalog;
  ItemsPage? _page;
  bool _busy = false;
  int _asked = 0;

  /// The text [_page] answers.
  String _answered = '';

  /// Why the text asked last was not answered.
  ApiRefusal? _error;

  /// Completed to give up the search on its way, when another is asked or the page goes.
  Completer<void> _reading = Completer();

  @override
  void initState() {
    super.initState();
    if (widget.text.trim().isNotEmpty) Future.microtask(() => mounted ? _search(widget.text) : null);
    _takeTypes();
  }

  @override
  void didUpdateWidget(SearchPage old) {
    super.didUpdateWidget(old);
    if (old.types != widget.types) _takeTypes();
  }

  void _takeTypes() => widget.types.then((c) {
    if (mounted) setState(() => _catalog = c);
  }, onError: (Object _) {});

  @override
  void dispose() {
    _typing?.cancel();
    _reading.complete();
    _text.dispose();
    super.dispose();
  }

  void _changed(String text) {
    widget.onText?.call(text);
    _typing?.cancel();
    _typing = Timer(const Duration(milliseconds: 300), () => _search(text));
  }

  Future<void> _search(String text) async {
    // A text still waiting to be asked is older than this one.
    _typing?.cancel();
    final query = text.trim();
    final asked = ++_asked;
    _reading.complete();
    final reading = _reading = Completer();
    if (query.isEmpty) {
      setState(() {
        _page = null;
        _error = null;
        _busy = false;
      });
      return;
    }
    setState(() {
      _error = null;
      _busy = true;
    });
    try {
      final page = await widget.api.items(query: query, cancel: reading.future);
      if (mounted && asked == _asked) _show(query, page);
    } on ApiRefusal catch (e) {
      if (!mounted || asked != _asked) return;
      // A query the node cannot read yet (an open quote) shows nothing until it can.
      if (e.status == 400) return _show(query, const ItemsPage(total: 0, items: []));
      setState(() {
        _page = null;
        _error = e;
        _busy = false;
      });
    }
  }

  void _show(String query, ItemsPage page) => setState(() {
    _page = page;
    _answered = query;
    _busy = false;
  });

  @override
  Widget build(BuildContext context) {
    final page = _page;
    final catalog = _catalog ?? const Catalog([]);
    return Scaffold(
      appBar: AppBar(
        titleSpacing: 0,
        title: TextField(
          key: const ValueKey('search-field'),
          controller: _text,
          autofocus: true,
          textInputAction: TextInputAction.search,
          decoration: InputDecoration(
            hintText: strings.searchHint,
            prefixIcon: const Icon(Icons.search),
            isDense: true,
            suffixIcon: _text.text.isEmpty
                ? null
                : IconButton(
                    tooltip: strings.clearFilters,
                    icon: const Icon(Icons.close),
                    onPressed: () {
                      _text.clear();
                      widget.onText?.call('');
                      _search('');
                    },
                  ),
          ),
          onChanged: _changed,
          onSubmitted: _search,
        ),
        actions: const [SizedBox(width: 12)],
      ),
      body: switch (page) {
        null when _error != null => LoadFailed(error: _error!, onRetry: () => _search(_text.text)),
        null when _busy => const CardGridSkeleton(),
        null => const SizedBox(),
        ItemsPage(items: []) => Center(child: Text(strings.noResults)),
        final ItemsPage p => CardView(
          items: p.items,
          catalog: catalog,
          api: widget.api,
          onOpen: widget.onOpen,
          question: _answered,
        ),
      },
    );
  }
}
