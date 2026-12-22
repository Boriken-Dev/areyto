import 'dart:async';

import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../player/player_page.dart';
import '../player/transport.dart';
import '../shell/scaffold_shell.dart';
import '../strings.dart';
import '../targets/registry.dart';
import '../theme.dart';
import '../views/artwork.dart';
import '../views/card.dart';

/// A length as a person reads it: `1 h 42 min`, `3 min`, `40 s`.
String runningTime(Duration d) {
  if (d.inMinutes == 0) return '${d.inSeconds} s';
  final h = d.inHours, m = d.inMinutes % 60;
  return h == 0 ? '$m min' : (m == 0 ? '$h h' : '$h h $m min');
}

/// The short facts under an item's title: its year, its length or count of units, then the first values of the
/// facets its kind shows on its page.
List<String> factsOf(Item item, List<FacetValue> values, ItemKindInfo? kind) {
  String valueOf(String facet) =>
      values.where((v) => v.facet == facet).map((v) => v.shown).where((s) => s.isNotEmpty).join(', ');
  final facts = <String>[];
  final year = valueOf('year');
  if (year.isNotEmpty) facts.add(year);
  final length = item.shape.stream?.durationMs;
  if (length != null && length > 0) facts.add(runningTime(Duration(milliseconds: length)));
  final sequence = item.shape.sequence;
  if (sequence != null && sequence.count > 0) {
    facts.add('${sequence.count} ${sequence.unit}${sequence.count == 1 ? '' : 's'}');
  }
  for (final facet in kind?.detail ?? const <String>[]) {
    if (facts.length >= 5) break;
    if (const {'year', 'title', 'summary'}.contains(facet)) continue;
    final v = valueOf(facet);
    if (v.isNotEmpty && v.length <= 40) facts.add(v);
  }
  return facts;
}

/// One item's page: its picture behind its title, its poster, the facts, its overview, Play or Resume, then its
/// chapters to jump to, its parts and every facet value with where it came from. A run of chapters can be made an
/// entry of its own.
class ItemPage extends StatefulWidget {
  const ItemPage({
    super.key,
    required this.item,
    required this.api,
    required this.registry,
    this.catalog,
    this.onSearch,
  });

  final Item item;
  final AreytoApi api;
  final TargetRegistry registry;
  final Catalog? catalog;
  final VoidCallback? onSearch;

  @override
  State<ItemPage> createState() => _ItemPageState();
}

class _ItemPageState extends State<ItemPage> {
  ItemDetail? _detail;
  List<Item>? _parts;

  @override
  void initState() {
    super.initState();
    _load();
  }

  Future<void> _load() async {
    try {
      final detail = await widget.api.item(widget.item.ref);
      if (!mounted) return;
      setState(() => _detail = detail);
      if (detail.parts.isNotEmpty || widget.item.shape.structure == 'container') await _loadParts();
    } on ApiRefusal catch (e) {
      if (e.unauthorized) rethrow;
    }
  }

  Future<void> _loadParts() async {
    try {
      final parts = await widget.api.parts(widget.item.ref);
      if (mounted) setState(() => _parts = parts);
    } on ApiRefusal {
      if (mounted) setState(() => _parts = const []);
    }
  }

  /// The item as its page knows it: the node's fresh copy, with the person's state the listing carried.
  Item get _item {
    final fresh = _detail?.item;
    if (fresh == null || fresh.ref.isEmpty) return widget.item;
    return fresh.listed(values: widget.item.values, state: widget.item.state);
  }

  Future<void> _open(Item other) => Navigator.of(context).push(
    MaterialPageRoute<void>(
      builder: (_) => ItemPage(
        item: other,
        api: widget.api,
        registry: widget.registry,
        catalog: widget.catalog,
        onSearch: widget.onSearch,
      ),
    ),
  );

  Future<void> _play(Item item, {Chapter? chapter}) async {
    final chapters = item.ref == widget.item.ref ? (_detail?.chapters ?? const <Chapter>[]) : const <Chapter>[];
    await Navigator.of(context).push(
      MaterialPageRoute<void>(
        fullscreenDialog: true,
        builder: (_) => PlayerPage(
          item: chapter == null ? item : atChapter(item, chapter),
          api: widget.api,
          registry: widget.registry,
          chapters: chapters,
        ),
      ),
    );
  }

  Future<void> _makeEntry(List<Chapter> chapters) async {
    final made = await showDialog<(String, int, int)>(
      context: context,
      builder: (_) => EntryDialog(chapters: chapters),
    );
    if (made == null || !mounted) return;
    final (title, first, last) = made;
    final messenger = ScaffoldMessenger.of(context);
    try {
      await widget.api.makePart(widget.item.ref, title: title, first: first, last: last);
      messenger.showSnackBar(SnackBar(content: Text(strings.entryMade(title))));
      await _loadParts();
    } on ApiRefusal catch (e) {
      messenger.showSnackBar(SnackBar(content: Text(e.status == 403 ? strings.notAllowed : '$e')));
    }
  }

  @override
  Widget build(BuildContext context) {
    final item = _item;
    final detail = _detail;
    final catalog = widget.catalog ?? const Catalog([]);
    final kind = catalog.kindOf(item);
    final values = detail?.values ?? const <FacetValue>[];
    final chapters = detail?.chapters ?? const <Chapter>[];
    final parts = _parts;
    final layout = LayoutClass.at(context);
    final compact = layout == LayoutClass.compact;
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final size = MediaQuery.sizeOf(context);
    final backdropHeight = compact ? (size.width * 0.72).clamp(220.0, 420.0) : (size.height * 0.5).clamp(300.0, 520.0);
    final aspect = cardAspect(kind?.card);
    final posterWidth = compact ? 112.0 : (layout == LayoutClass.medium ? 160.0 : 200.0);
    final summary = values.where((v) => v.facet == 'summary').map((v) => v.shown).firstOrNull ?? '';
    final container = item.shape.structure == 'container';
    final playable = !container || (parts?.isNotEmpty ?? false);
    final pad = compact ? 16.0 : 40.0;

    final head = Row(
      crossAxisAlignment: CrossAxisAlignment.end,
      children: [
        SizedBox(
          width: aspect > 1.2 ? posterWidth * 1.6 : posterWidth,
          child: AspectRatio(
            aspectRatio: aspect,
            child: DecoratedBox(
              decoration: BoxDecoration(
                borderRadius: BorderRadius.circular(10),
                boxShadow: [BoxShadow(color: scheme.shadow.withValues(alpha: 0.6), blurRadius: 18)],
              ),
              child: ClipRRect(
                key: const ValueKey('item-poster'),
                borderRadius: BorderRadius.circular(10),
                child: ItemArt(item: item, api: widget.api, roles: ArtUse.forAspect(aspect)),
              ),
            ),
          ),
        ),
        SizedBox(width: compact ? 14 : 24),
        Expanded(
          child: Column(
            crossAxisAlignment: CrossAxisAlignment.start,
            mainAxisSize: MainAxisSize.min,
            children: [
              Text(
                (kind?.title ?? item.itemKind).toUpperCase(),
                style: theme.textTheme.labelMedium?.copyWith(color: scheme.primary, letterSpacing: 1.4),
              ),
              const SizedBox(height: 4),
              Text(
                item.title ?? strings.untitled,
                maxLines: 3,
                overflow: TextOverflow.ellipsis,
                style: compact ? theme.textTheme.headlineSmall : theme.textTheme.headlineLarge,
              ),
              const SizedBox(height: 6),
              Text(
                factsOf(item, values, kind).join('  ·  '),
                key: const ValueKey('item-facts'),
                style: theme.textTheme.bodyMedium?.copyWith(color: scheme.onSurfaceVariant),
              ),
            ],
          ),
        ),
      ],
    );

    final progress = item.progress;
    final actions = Wrap(
      spacing: 12,
      runSpacing: 8,
      crossAxisAlignment: WrapCrossAlignment.center,
      children: [
        if (playable)
          FilledButton.icon(
            key: const ValueKey('item-play'),
            onPressed: () => _play(container ? parts!.first : item),
            icon: const Icon(Icons.play_arrow_rounded),
            label: Text(item.inProgress ? strings.resume : strings.play),
          ),
        if (chapters.isNotEmpty)
          OutlinedButton.icon(
            key: const ValueKey('item-make-entry'),
            onPressed: () => _makeEntry(chapters),
            icon: const Icon(Icons.playlist_add),
            label: Text(strings.makeEntry),
          ),
        if (progress != null && item.inProgress)
          SizedBox(
            width: 120,
            child: LinearProgressIndicator(value: progress, minHeight: 4, borderRadius: BorderRadius.circular(2)),
          ),
      ],
    );

    return Scaffold(
      extendBodyBehindAppBar: true,
      appBar: AppBar(
        backgroundColor: Colors.transparent,
        actions: [
          if (widget.onSearch != null)
            IconButton(tooltip: strings.search, icon: const Icon(Icons.search), onPressed: widget.onSearch),
          const SizedBox(width: 4),
        ],
      ),
      body: CustomScrollView(
        slivers: [
          SliverToBoxAdapter(
            child: Stack(
              children: [
                Positioned(
                  left: 0,
                  right: 0,
                  top: 0,
                  height: backdropHeight,
                  child: Stack(
                    fit: StackFit.expand,
                    children: [
                      ItemArt(
                        key: const ValueKey('item-backdrop'),
                        item: item,
                        api: widget.api,
                        roles: ArtUse.backdrop,
                        alignment: Alignment.topCenter,
                        fallback: KindTile(item: item, iconSize: 0),
                      ),
                      DecoratedBox(decoration: BoxDecoration(gradient: scrim(scheme, start: 0.2))),
                      if (!compact)
                        DecoratedBox(
                          decoration: BoxDecoration(
                            gradient: scrim(scheme, from: Alignment.centerRight, to: Alignment.centerLeft, start: 0.45),
                          ),
                        ),
                    ],
                  ),
                ),
                Padding(
                  // The head rises into the foot of the picture, where the scrim has darkened it.
                  padding: EdgeInsets.fromLTRB(pad, backdropHeight - posterWidth * (compact ? 0.75 : 0.9), pad, 8),
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      head,
                      const SizedBox(height: 20),
                      actions,
                      if (summary.isNotEmpty) ...[
                        const SizedBox(height: 20),
                        ConstrainedBox(
                          constraints: const BoxConstraints(maxWidth: 760),
                          child: _Overview(text: summary),
                        ),
                      ],
                      const SizedBox(height: 16),
                    ],
                  ),
                ),
              ],
            ),
          ),
          if (chapters.isNotEmpty) ...[
            _heading(strings.chapters, pad, theme),
            SliverToBoxAdapter(
              child: ChapterStrip(
                item: item,
                api: widget.api,
                chapters: chapters,
                padding: pad,
                onPick: (c) => _play(item, chapter: c),
              ),
            ),
          ],
          if (parts != null && parts.isNotEmpty) ...[
            _heading('${strings.parts}  ·  ${strings.partsCount(parts.length)}', pad, theme),
            SliverPadding(
              padding: EdgeInsets.symmetric(horizontal: pad - 8),
              sliver: SliverList.list(
                children: [
                  for (var i = 0; i < parts.length; i++)
                    PartRow(index: i, part: parts[i], api: widget.api, catalog: catalog, onOpen: _open, onPlay: _play),
                ],
              ),
            ),
          ],
          if (values.isNotEmpty) ...[
            _heading(strings.details, pad, theme),
            SliverPadding(
              padding: EdgeInsets.symmetric(horizontal: pad - 8),
              sliver: SliverToBoxAdapter(
                child: FacetTable(values: values, catalog: catalog),
              ),
            ),
          ],
          SliverToBoxAdapter(child: SizedBox(height: 32 + MediaQuery.paddingOf(context).bottom)),
        ],
      ),
    );
  }

  Widget _heading(String text, double pad, ThemeData theme) => SliverPadding(
    padding: EdgeInsets.fromLTRB(pad, 8, pad, 10),
    sliver: SliverToBoxAdapter(child: Text(text, style: theme.textTheme.titleLarge)),
  );
}

/// An overview, a few lines until tapped.
class _Overview extends StatefulWidget {
  const _Overview({required this.text});

  final String text;

  @override
  State<_Overview> createState() => _OverviewState();
}

class _OverviewState extends State<_Overview> {
  bool _open = false;

  @override
  Widget build(BuildContext context) => InkWell(
    onTap: () => setState(() => _open = !_open),
    child: Text(
      widget.text,
      key: const ValueKey('item-overview'),
      maxLines: _open ? null : 4,
      overflow: _open ? null : TextOverflow.ellipsis,
      style: Theme.of(context).textTheme.bodyLarge?.copyWith(height: 1.45),
    ),
  );
}

/// The chapters as a strip of cards to jump to: the item's picture dimmed, the chapter's number, title and start.
class ChapterStrip extends StatelessWidget {
  const ChapterStrip({
    super.key,
    required this.item,
    required this.api,
    required this.chapters,
    required this.onPick,
    this.padding = 16,
  });

  final Item item;
  final AreytoApi api;
  final List<Chapter> chapters;
  final ValueChanged<Chapter> onPick;
  final double padding;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final width = LayoutClass.at(context) == LayoutClass.compact ? 200.0 : 240.0;
    return SizedBox(
      height: width * 9 / 16 + 52,
      child: ListView.separated(
        scrollDirection: Axis.horizontal,
        padding: EdgeInsets.symmetric(horizontal: padding),
        itemCount: chapters.length,
        separatorBuilder: (_, _) => const SizedBox(width: 12),
        itemBuilder: (context, i) {
          final c = chapters[i];
          final start = c.selector.start;
          final unit = c.selector.firstUnit;
          return SizedBox(
            width: width,
            child: InkWell(
              key: ValueKey('chapter:$i'),
              borderRadius: BorderRadius.circular(10),
              onTap: () => onPick(c),
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  AspectRatio(
                    aspectRatio: 16 / 9,
                    child: ClipRRect(
                      borderRadius: BorderRadius.circular(10),
                      child: Stack(
                        fit: StackFit.expand,
                        children: [
                          Opacity(
                            opacity: 0.45,
                            child: ItemArt(
                              item: item,
                              api: api,
                              roles: ArtUse.wide,
                              fallback: KindTile(item: item, iconSize: 0),
                            ),
                          ),
                          Center(
                            child: Text(
                              '${i + 1}',
                              style: theme.textTheme.displaySmall?.copyWith(
                                fontWeight: FontWeight.w800,
                                color: scheme.onSurface,
                              ),
                            ),
                          ),
                          if (start != null || unit != null)
                            Positioned(
                              right: 8,
                              bottom: 6,
                              child: Text(
                                start != null ? clockText(start) : '${unit! + 1}',
                                style: theme.textTheme.labelMedium,
                              ),
                            ),
                        ],
                      ),
                    ),
                  ),
                  const SizedBox(height: 6),
                  Text(
                    c.title.isEmpty ? strings.chapterNumber(i + 1) : c.title,
                    maxLines: 2,
                    overflow: TextOverflow.ellipsis,
                    style: theme.textTheme.bodyMedium,
                  ),
                ],
              ),
            ),
          );
        },
      ),
    );
  }
}

/// A part as an entry of a list: its number, its picture, its title and kind, the person's progress, and play.
class PartRow extends StatelessWidget {
  const PartRow({
    super.key,
    required this.index,
    required this.part,
    required this.api,
    required this.catalog,
    this.onOpen,
    this.onPlay,
  });

  final int index;
  final Item part;
  final AreytoApi api;
  final Catalog catalog;
  final ValueChanged<Item>? onOpen;
  final ValueChanged<Item>? onPlay;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final aspect = cardAspect(catalog.kindOf(part)?.card);
    final wide = aspect > 1.2;
    final length = part.shape.stream?.durationMs;
    final progress = part.progress;
    return InkWell(
      key: ValueKey('part:${part.ref}'),
      borderRadius: BorderRadius.circular(10),
      onTap: onOpen == null ? null : () => onOpen!(part),
      child: Padding(
        padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 6),
        child: Row(
          children: [
            SizedBox(
              width: 28,
              child: Text('${index + 1}', style: theme.textTheme.titleMedium, textAlign: TextAlign.center),
            ),
            const SizedBox(width: 8),
            SizedBox(
              width: wide ? 112 : 56,
              child: AspectRatio(
                aspectRatio: wide ? 16 / 9 : 1,
                child: ClipRRect(
                  borderRadius: BorderRadius.circular(6),
                  child: ItemArt(item: part, api: api, roles: wide ? ArtUse.wide : ArtUse.square, iconSize: 22),
                ),
              ),
            ),
            const SizedBox(width: 12),
            Expanded(
              child: Column(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  Text(part.title ?? strings.untitled, maxLines: 2, overflow: TextOverflow.ellipsis),
                  Text(
                    [
                      catalog.kindOf(part)?.title ?? part.itemKind,
                      if (length != null && length > 0) runningTime(Duration(milliseconds: length)),
                    ].join('  ·  '),
                    style: theme.textTheme.bodySmall?.copyWith(color: theme.colorScheme.onSurfaceVariant),
                  ),
                  if (progress != null)
                    Padding(
                      padding: const EdgeInsets.only(top: 4),
                      child: LinearProgressIndicator(value: progress, minHeight: 3),
                    ),
                ],
              ),
            ),
            if (onPlay != null && part.shape.structure != 'container')
              IconButton(
                tooltip: strings.play,
                icon: const Icon(Icons.play_circle_outline),
                onPressed: () => onPlay!(part),
              ),
          ],
        ),
      ),
    );
  }
}

/// Every facet value with its facet's title and, when known, where it came from.
class FacetTable extends StatelessWidget {
  const FacetTable({super.key, required this.values, required this.catalog});

  final List<FacetValue> values;
  final Catalog catalog;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final muted = theme.textTheme.bodySmall?.copyWith(color: theme.colorScheme.onSurfaceVariant);
    return Column(
      children: [
        for (final v in values)
          if (v.facet != 'summary' && v.shown.isNotEmpty)
            Padding(
              padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 6),
              child: Row(
                crossAxisAlignment: CrossAxisAlignment.start,
                children: [
                  SizedBox(width: 140, child: Text(catalog.facetTitle(v.facet), style: muted)),
                  Expanded(child: Text(v.shown)),
                  if (v.source != null) Text(strings.from(v.source!), style: muted),
                ],
              ),
            ),
      ],
    );
  }
}

/// Asks which run of chapters makes an entry, and its name: answers the name and the first and last chapter's
/// positions, from 0.
class EntryDialog extends StatefulWidget {
  const EntryDialog({super.key, required this.chapters});

  final List<Chapter> chapters;

  @override
  State<EntryDialog> createState() => _EntryDialogState();
}

class _EntryDialogState extends State<EntryDialog> {
  final TextEditingController _name = TextEditingController();
  int _first = 0;
  late int _last = 0;

  @override
  void dispose() {
    _name.dispose();
    super.dispose();
  }

  String _title(int i) {
    final t = widget.chapters[i].title;
    return '${i + 1}. ${t.isEmpty ? strings.chapterNumber(i + 1) : t}';
  }

  @override
  Widget build(BuildContext context) {
    final chapters = widget.chapters;
    final ready = _name.text.trim().isNotEmpty && _first <= _last;
    DropdownButtonFormField<int> pick(Key key, String label, int value, ValueChanged<int> set, {int from = 0}) =>
        DropdownButtonFormField<int>(
          key: key,
          initialValue: value,
          isExpanded: true,
          decoration: InputDecoration(labelText: label),
          items: [
            for (var i = from; i < chapters.length; i++)
              DropdownMenuItem(
                value: i,
                child: Text(_title(i), overflow: TextOverflow.ellipsis),
              ),
          ],
          onChanged: (v) {
            if (v != null) setState(() => set(v));
          },
        );
    return AlertDialog(
      title: Text(strings.makeEntry),
      content: SizedBox(
        width: 420,
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            TextField(
              key: const ValueKey('entry-name'),
              controller: _name,
              autofocus: true,
              decoration: InputDecoration(labelText: strings.entryName),
              onChanged: (_) => setState(() {}),
            ),
            const SizedBox(height: 12),
            pick(const ValueKey('entry-first'), strings.firstChapter, _first, (v) {
              _first = v;
              if (_last < v) _last = v;
            }),
            const SizedBox(height: 12),
            pick(ValueKey('entry-last:$_first'), strings.lastChapter, _last, (v) => _last = v, from: _first),
          ],
        ),
      ),
      actions: [
        TextButton(onPressed: () => Navigator.of(context).pop(), child: Text(strings.cancel)),
        FilledButton(
          key: const ValueKey('entry-create'),
          onPressed: ready ? () => Navigator.of(context).pop((_name.text.trim(), _first, _last)) : null,
          child: Text(strings.create),
        ),
      ],
    );
  }
}
