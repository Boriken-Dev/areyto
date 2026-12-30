import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../player/progress.dart' show placesKept;
import '../shell/scaffold_shell.dart';
import '../strings.dart';
import '../views/card.dart' show cardAspect;
import '../views/failed.dart';
import '../views/rows.dart';
import 'item.dart' show OpenItem;
import 'library.dart' show topOfCatalog;

/// The query of what the person is going on with: the node answers it from their own state, anywhere in the catalog.
const String goingQuery = 'state:going';

/// The order that puts what the person played latest first.
const String playedFirst = 'played';

/// The key of the row of what the person is going on with.
const String continueKey = 'continue';

/// The items begun and not finished among [items], the latest played first: the node answers `state:going` by the
/// place kept, and a place at the very end counts as finished here.
List<Item> goingOn(Iterable<Item> items) {
  final seen = <String>{};
  final going = [
    for (final i in items)
      if (i.inProgress && seen.add(i.ref)) i,
  ];
  going.sort((a, b) => (b.state?.lastPlayed ?? '').compareTo(a.state?.lastPlayed ?? ''));
  return going;
}

/// One row of the home as it stands: still coming ([loading]), its items, or why it failed.
class HomeRow {
  const HomeRow({this.items, this.error});

  final List<Item>? items;
  final ApiRefusal? error;

  bool get loading => items == null && error == null;
}

/// What a home showed, kept for when it is shown again (per node): the rows by key, the hero, and how far it was
/// scrolled.
class _Kept {
  Map<String, List<Item>> rows = {};
  Item? hero;
  double offset = 0;
}

final Expando<Map<String, _Kept>> _kept = Expando('home');

/// The home: one item's picture and title at the top with Play and More, then rows that scroll sideways: what the
/// person is going on with, then each library's. Each row is asked of the node on its own and drawn when it comes,
/// a place of its size standing for it until then; one slow or failed row holds back no other. Shown again (coming
/// back from an item, or from another section), it shows what it had at once, where it was scrolled, and reads it
/// anew; what it still waits for when it goes is dropped.
class HomeSection extends StatefulWidget {
  const HomeSection({
    super.key,
    required this.api,
    required this.libraries,
    required this.types,
    this.onOpen,
    this.onPlay,
    this.onLibrary,
    this.perRow = 24,
  });

  final AreytoApi api;
  final List<LibraryInfo> libraries;
  final Future<Catalog> types;

  /// Opens an item's page, or a still among its row; the home reads again when what this answers completes.
  final OpenItem? onOpen;

  /// Plays an item at once.
  final FutureOr<void> Function(Item item)? onPlay;

  /// Shows a library whole.
  final ValueChanged<LibraryInfo>? onLibrary;

  /// The most items a row asks for.
  final int perRow;

  @override
  State<HomeSection> createState() => _HomeSectionState();
}

class _HomeSectionState extends State<HomeSection> with ShownAgain {
  Catalog? _catalog;
  final Map<String, HomeRow> _rows = {};
  Item? _hero;
  late ScrollController _scroll;

  /// Completed to drop what is still asked when the home goes or reads again.
  Completer<void> _cancel = Completer();

  late StreamSubscription<(String, UserState)> _places;

  /// The libraries a row each, or one row of everything when there are none.
  List<LibraryInfo> get _libraries =>
      widget.libraries.isEmpty ? [LibraryInfo(id: '', name: strings.everything)] : widget.libraries;

  String get _keptKey => [for (final l in widget.libraries) l.id].join('\n');

  _Kept get _store => (_kept[widget.api] ??= {}).putIfAbsent(_keptKey, _Kept.new);

  @override
  void initState() {
    super.initState();
    final kept = _store;
    for (final MapEntry(:key, :value) in kept.rows.entries) {
      _rows[key] = HomeRow(items: value);
    }
    _hero = kept.hero;
    _scroll = ScrollController(initialScrollOffset: kept.offset);
    _scroll.addListener(() => _store.offset = _scroll.offset);
    _places = placesKept(widget.api).listen(_placed);
    unawaited(_load());
  }

  /// A player's last write may land after the home has read its rows, which are then read again. One behind another
  /// page reads when it is shown again.
  void _placed((String, UserState) kept) {
    if (mounted && isShown) unawaited(_load());
  }

  @override
  void didUpdateWidget(HomeSection old) {
    super.didUpdateWidget(old);
    if (old.api != widget.api) {
      _places.cancel();
      _places = placesKept(widget.api).listen(_placed);
    }
    if (old.libraries != widget.libraries || old.api != widget.api) {
      unawaited(_load());
    } else if (old.types != widget.types) {
      _takeTypes();
    }
  }

  void _takeTypes() =>
      unawaited(widget.types.then((c) => mounted ? setState(() => _catalog = c) : null, onError: (_) => null));

  @override
  void shownAgain() => unawaited(_load());

  @override
  void dispose() {
    if (!_cancel.isCompleted) _cancel.complete();
    _places.cancel();
    _scroll.dispose();
    super.dispose();
  }

  /// Asks for every row at once; each is drawn when it comes, what was shown staying until then. Completes when
  /// every row has come or failed.
  Future<void> _load() {
    if (!_cancel.isCompleted) _cancel.complete();
    final cancel = _cancel = Completer();
    _takeTypes();
    return Future.wait([
      _row(continueKey, () async {
        final page = await widget.api.items(
          query: goingQuery,
          sort: playedFirst,
          limit: widget.perRow,
          cancel: cancel.future,
        );
        return goingOn(page.items);
      }, cancel),
      for (final l in _libraries)
        _row('library:${l.id}', () async {
          final page = await widget.api.items(
            query: '${l.id.isEmpty ? '' : l.query} $topOfCatalog'.trim(),
            limit: widget.perRow,
            cancel: cancel.future,
          );
          return page.items;
        }, cancel),
    ]);
  }

  Future<void> _row(String key, Future<List<Item>> Function() read, Completer<void> cancel) async {
    {
      HomeRow row;
      try {
        row = HomeRow(items: await read());
      } on ApiRefusal catch (e) {
        row = HomeRow(error: e);
      }
      // A read the home dropped, or one it began again since, changes nothing.
      if (!mounted || cancel != _cancel) return;
      setState(() {
        final kept = _rows[key]?.items;
        // A failed refresh keeps what was shown, and why it is not newer; a failed first read says so.
        _rows[key] = row.error != null && kept != null ? HomeRow(items: kept, error: row.error) : row;
        if (row.items != null) _store.rows[key] = row.items!;
        _hero = _heroNow() ?? _pickHero() ?? _hero;
        _store.hero = _hero;
      });
    }
  }

  /// The hero as the rows have it now, so it plays from where the person is; null when no row has it any more
  /// (finished, or hidden).
  Item? _heroNow() {
    final ref = _hero?.ref;
    if (ref == null) return null;
    return [
      ...?_rows[continueKey]?.items,
      for (final l in _libraries) ...?_rows['library:${l.id}']?.items,
    ].where((i) => i.ref == ref).firstOrNull;
  }

  /// The hero, once the row of what the person goes on with and the first library's have come or failed: the latest
  /// gone on with that has a wide picture, else any with a picture, else the first item at all. It waits for no
  /// other row, and stays while a row has it.
  Item? _pickHero() {
    final going = _rows[continueKey];
    final first = _rows['library:${_libraries.first.id}'];
    if (going == null || going.loading || first == null || first.loading) return null;
    final all = [...?going.items, for (final l in _libraries) ...?_rows['library:${l.id}']?.items];
    bool wide(Item i) => i.artIn(const ['backdrop']) != null;
    return all.where(wide).firstOrNull ?? all.where((i) => i.art.isNotEmpty).firstOrNull ?? all.firstOrNull;
  }

  Future<void> _then(FutureOr<void> Function(Item)? action, Item item) async {
    await action?.call(item);
    if (mounted) unawaited(_load());
  }

  Future<void> _openIn(Item item, List<Item> row) async {
    await widget.onOpen?.call(item, among: row);
    if (mounted) unawaited(_load());
  }

  /// The shape a library's cards will have: what it showed before, else its types' first kind's.
  double _aspectOf(String key, LibraryInfo? library, Catalog? catalog) {
    final kept = _store.rows[key];
    if (kept != null && kept.isNotEmpty && catalog != null) return rowAspect(kept, catalog);
    if (catalog != null && library != null) {
      for (final t in catalog.types) {
        if (library.contentTypes.isEmpty || library.contentTypes.contains(t.id)) {
          final kind = t.itemKinds.firstOrNull;
          if (kind != null) return cardAspect(kind.card);
        }
      }
    }
    return 2 / 3;
  }

  Widget _rowOf(String key, String title, {LibraryInfo? library}) {
    final row = _rows[key];
    final catalog = _catalog;
    final open = widget.onOpen == null ? null : (Item i) => _openIn(i, row?.items ?? const []);
    if (row == null || row.loading || catalog == null) {
      // A row of what is gone on with, never seen yet, may come empty: it takes no place until it comes.
      if (key == continueKey && !_store.rows.containsKey(key)) return const SizedBox.shrink();
      return RowSkeleton(key: ValueKey('row-skeleton:$key'), title: title, aspect: _aspectOf(key, library, catalog));
    }
    if (row.items == null) {
      return Padding(
        key: ValueKey('row-failed:$key'),
        padding: const EdgeInsets.fromLTRB(16, 20, 16, 8),
        child: Row(
          children: [
            Expanded(child: Text(strings.rowFailed(title))),
            TextButton(onPressed: () => unawaited(_load()), child: Text(strings.retry)),
          ],
        ),
      );
    }
    final items = row.items!;
    if (items.isEmpty) return const SizedBox.shrink();
    return MediaRow(
      key: ValueKey(key == continueKey ? 'row:continue' : 'row:$key'),
      title: title,
      items: items,
      catalog: catalog,
      api: widget.api,
      onOpen: open,
      onSeeAll: widget.onLibrary == null || library == null || library.id.isEmpty
          ? null
          : () => widget.onLibrary!(library),
    );
  }

  @override
  Widget build(BuildContext context) {
    final catalog = _catalog;
    final hero = _hero;
    final settled = _rows.length > _libraries.length && _rows.values.every((r) => !r.loading);
    if (settled && hero == null && _rows.values.every((r) => r.items == null)) {
      return LoadFailed(error: _rows.values.first.error!, onRetry: () => unawaited(_load()));
    }
    if (settled && hero == null) return Center(child: Text(strings.empty));
    final going = _rows[continueKey]?.items ?? const <Item>[];
    final open = widget.onOpen == null ? null : (Item i) => _openIn(i, const []);
    final bottom = MediaQuery.paddingOf(context).bottom;
    // Why a row shown could not be read again.
    final stale = _rows.values.where((r) => r.items != null && r.error != null).map((r) => r.error!).firstOrNull;
    final rows = RefreshIndicator(
      onRefresh: _load,
      edgeOffset: stale == null ? MediaQuery.paddingOf(context).top : 0,
      child: ListView(
        key: const ValueKey('home'),
        controller: _scroll,
        padding: EdgeInsets.only(bottom: bottom + 24),
        children: [
          if (hero == null || catalog == null)
            const HeroSkeleton()
          else
            HomeHero(
              item: hero,
              api: widget.api,
              catalog: catalog,
              line: going.any((i) => i.ref == hero.ref) ? strings.continueRow : null,
              summary: hero.valueOf('summary'),
              onPlay: widget.onPlay == null ? null : () => _then(widget.onPlay, hero),
              onMore: open == null ? null : () => open(hero),
            ),
          _rowOf(continueKey, strings.continueRow),
          for (final l in _libraries) _rowOf('library:${l.id}', l.name, library: l),
        ],
      ),
    );
    return Column(
      children: [
        if (stale != null)
          SafeArea(
            bottom: false,
            child: FailedLine(
              words: '${strings.notReadAgain} ${failureWords(stale)}',
              onRetry: () => unawaited(_load()),
            ),
          ),
        // Keyed, so that the line coming and going does not build the rows anew.
        Expanded(
          key: const ValueKey('home-rows'),
          child: MediaQuery.removePadding(context: context, removeTop: stale != null, child: rows),
        ),
      ],
    );
  }
}
