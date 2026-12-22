import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../strings.dart';
import '../views/rows.dart';
import 'item.dart' show OpenItem;
import 'library.dart' show topOfCatalog;

/// What the home shows: the items to go on with, and the first of each library's.
class HomeRows {
  const HomeRows({required this.going, required this.libraries, required this.catalog});

  final List<Item> going;
  final List<(LibraryInfo, List<Item>)> libraries;
  final Catalog catalog;

  /// The item the hero shows: the latest one being gone on with that has a picture, else any with a picture, else the
  /// first item at all.
  Item? get hero {
    final all = [...going, for (final (_, items) in libraries) ...items];
    bool wide(Item i) => i.artIn(const ['backdrop']) != null;
    return all.where(wide).firstOrNull ?? all.where((i) => i.art.isNotEmpty).firstOrNull ?? all.firstOrNull;
  }

  bool get isEmpty => going.isEmpty && libraries.every((l) => l.$2.isEmpty);
}

/// The items begun and not finished among [items], the latest played first.
List<Item> goingOn(Iterable<Item> items) {
  final seen = <String>{};
  final going = [
    for (final i in items)
      if (i.inProgress && seen.add(i.ref)) i,
  ];
  going.sort((a, b) => (b.state?.lastPlayed ?? '').compareTo(a.state?.lastPlayed ?? ''));
  return going;
}

/// Reads what the home shows: a page of everything for what the person is going on with (members and parts too), and
/// a row's worth of the top of each library.
Future<HomeRows> loadHome(AreytoApi api, List<LibraryInfo> libraries, Future<Catalog> types, {int perRow = 24}) async {
  final catalog = await types;
  final everything = api.items(limit: 100);
  final top = libraries.isEmpty ? api.items(query: topOfCatalog, limit: perRow) : null;
  final rows = [
    for (final l in libraries)
      api.items(query: '${l.query} $topOfCatalog'.trim(), limit: perRow).then((p) => (l, p.items)),
  ];
  final all = await everything;
  final listed = await Future.wait(rows);
  return HomeRows(
    going: goingOn([...all.items, for (final (_, items) in listed) ...items]),
    libraries: top != null ? [(LibraryInfo(id: '', name: strings.everything), (await top).items)] : listed,
    catalog: catalog,
  );
}

/// The home: one item's picture and title at the top with Play and More, then rows that scroll sideways: what the
/// person is going on with, then each library's.
class HomeSection extends StatefulWidget {
  const HomeSection({
    super.key,
    required this.api,
    required this.libraries,
    required this.types,
    this.onOpen,
    this.onPlay,
    this.onLibrary,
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

  @override
  State<HomeSection> createState() => _HomeSectionState();
}

class _HomeSectionState extends State<HomeSection> {
  HomeRows? _rows;
  Object? _error;

  @override
  void initState() {
    super.initState();
    _load();
  }

  @override
  void didUpdateWidget(HomeSection old) {
    super.didUpdateWidget(old);
    if (old.libraries != widget.libraries || old.api != widget.api) _load();
  }

  Future<void> _load() async {
    try {
      final rows = await loadHome(widget.api, widget.libraries, widget.types);
      if (mounted) {
        setState(() {
          _rows = rows;
          _error = null;
        });
      }
    } on ApiRefusal catch (e) {
      if (mounted) setState(() => _error = e);
    }
  }

  Future<void> _then(FutureOr<void> Function(Item)? action, Item item) async {
    await action?.call(item);
    if (mounted) _load();
  }

  Future<void> _openIn(Item item, List<Item> row) async {
    await widget.onOpen?.call(item, among: row);
    if (mounted) _load();
  }

  @override
  Widget build(BuildContext context) {
    final rows = _rows;
    if (_error != null && rows == null) return Center(child: Text('$_error'));
    if (rows == null) {
      return ListView(
        physics: const NeverScrollableScrollPhysics(),
        padding: EdgeInsets.zero,
        children: const [
          HeroSkeleton(),
          RowSkeleton(),
          RowSkeleton(aspect: 16 / 9),
        ],
      );
    }
    final hero = rows.hero;
    if (hero == null) {
      return Center(child: Text(strings.empty));
    }
    final open = widget.onOpen == null ? null : (Item i) => _openIn(i, const []);
    final bottom = MediaQuery.paddingOf(context).bottom;
    return RefreshIndicator(
      onRefresh: _load,
      edgeOffset: MediaQuery.paddingOf(context).top,
      child: ListView(
        key: const ValueKey('home'),
        padding: EdgeInsets.only(bottom: bottom + 24),
        children: [
          HomeHero(
            item: hero,
            api: widget.api,
            catalog: rows.catalog,
            line: rows.going.contains(hero) ? strings.continueRow : null,
            summary: hero.valueOf('summary'),
            onPlay: widget.onPlay == null ? null : () => _then(widget.onPlay, hero),
            onMore: open == null ? null : () => open(hero),
          ),
          if (rows.going.isNotEmpty)
            MediaRow(
              key: const ValueKey('row:continue'),
              title: strings.continueRow,
              items: rows.going,
              catalog: rows.catalog,
              api: widget.api,
              onOpen: open == null ? null : (i) => _openIn(i, rows.going),
            ),
          for (final (library, items) in rows.libraries)
            if (items.isNotEmpty)
              MediaRow(
                key: ValueKey('row:library:${library.id}'),
                title: library.name,
                items: items,
                catalog: rows.catalog,
                api: widget.api,
                onOpen: open == null ? null : (i) => _openIn(i, items),
                onSeeAll: widget.onLibrary == null || library.id.isEmpty ? null : () => widget.onLibrary!(library),
              ),
        ],
      ),
    );
  }
}
