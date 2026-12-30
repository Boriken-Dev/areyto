import 'dart:async';

import 'package:caney/measures.dart' show clockText;
import 'package:caney/shell.dart' show DeferredPart;
import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../deferred.dart';
import '../player/player_page.dart' deferred as player;
import '../player/progress.dart' show placesKept;
import '../shell/scaffold_shell.dart';
import '../strings.dart';
import '../targets/picture.dart';
import '../targets/registry.dart';
import '../theme.dart';
import '../views/artwork.dart';
import '../views/card.dart';
import '../views/failed.dart';
import '../views/hiding.dart';
import '../views/media_info.dart';

final DeferredPart _playerPart = DeferredPart(player.loadLibrary);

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
  final rating = values.where((v) => v.facet == 'rating' && v.value is num).map((v) => v.value! as num).firstOrNull;
  if (rating != null && rating > 0) facts.add(strings.rated(rating.toStringAsFixed(1)));
  final age = valueOf('age_rating');
  if (age.isNotEmpty && age.length <= 12) facts.add(age);
  for (final facet in kind?.detail ?? const <String>[]) {
    if (facts.length >= 5) break;
    if (const {'year', 'title', 'summary', 'rating', 'age_rating'}.contains(facet)) continue;
    final v = valueOf(facet);
    if (v.isNotEmpty && v.length <= 40) facts.add(v);
  }
  return facts;
}

/// Opens an item; [among] is the set it was picked from, which a still is stepped through in.
typedef OpenItem = FutureOr<void> Function(Item item, {List<Item> among});

/// Plays [item] (at a chapter's start when one was chosen), with the whole's [chapters], stepping through [among].
typedef PlayItem = Future<void> Function(Item item, {List<Chapter> chapters, List<Item> among});

/// Whether the person has finished [item]: played to its end and not begun again.
bool finished(Item item) => (item.state?.played ?? 0) > 0 && !item.inProgress;

/// What a container's Play plays: its first member not finished, else its first.
Item? firstToPlay(List<Item> members) => members.where((m) => !finished(m)).firstOrNull ?? members.firstOrNull;

/// One item's page: its picture behind its title, its poster, the facts, its overview, Play or Resume, then its
/// chapters to jump to, a container's members as cards or a whole's parts as a list, and every facet value with where
/// it came from. A run of chapters can be made an entry of its own. An item nothing here plays says why in one line in
/// place of Play; a container of stills opens straight to their grid. Its menu hides it, or shows it again, for the
/// person and, with the right to change metadata, for everyone; one out of view is marked hidden.
class ItemPage extends StatefulWidget {
  const ItemPage({
    super.key,
    required this.item,
    required this.api,
    required this.registry,
    this.catalog,
    this.onSearch,
    this.onOpen,
    this.onPlay,
  });

  final Item item;
  final AreytoApi api;
  final TargetRegistry registry;
  final Catalog? catalog;
  final VoidCallback? onSearch;

  /// Opens another item (a member, a part); a page of its own when unset.
  final OpenItem? onOpen;

  /// Plays the item or one of its members; the player over this page when unset.
  final PlayItem? onPlay;

  @override
  State<ItemPage> createState() => _ItemPageState();
}

class _ItemPageState extends State<ItemPage> {
  ItemDetail? _detail;
  List<Item>? _parts;

  /// Why the detail asked last did not come.
  ApiRefusal? _unread;

  /// The node's targets that play the item; `null` until it answers.
  List<Offer>? _offers;

  /// What the node's lookups found the item may be; `null` until it answers, or when it cannot say.
  ItemMatches? _matches;

  /// The person's state as this page or a player last wrote it; the listing's until then.
  UserState? _state;

  /// The states players wrote while this page was open, by ref: newer than any listing of the parts.
  final Map<String, UserState> _written = {};
  late final StreamSubscription<(String, UserState)> _places;

  /// Count the readings asked, so that an answer that comes after a later one is dropped.
  int _detailsAsked = 0;
  int _partsAsked = 0;
  int _matchesAsked = 0;

  @override
  void initState() {
    super.initState();
    _places = placesKept(widget.api).listen(_placed);
    if (widget.item.state == null) unawaited(_loadState());
    _load();
  }

  @override
  void dispose() {
    _places.cancel();
    super.dispose();
  }

  void _placed((String, UserState) kept) {
    final (ref, state) = kept;
    if (!mounted) return;
    setState(() {
      _written[ref] = state;
      if (ref == widget.item.ref) _state = state;
    });
  }

  Future<void> _load() async {
    widget.api
        .targets(widget.item.ref)
        .then(
          (o) {
            if (mounted) setState(() => _offers = o.where((o) => o.fit.plays).toList());
          },
          onError: (Object _) {
            if (mounted) setState(() => _offers = const []);
          },
        );
    unawaited(_loadMatches());
    await _readDetail();
  }

  /// The person's state of an item that came with none, as one opened by a link does: what a player or this page
  /// wrote meanwhile is newer and stays.
  Future<void> _loadState() async {
    try {
      final state = await widget.api.state(widget.item.ref);
      if (mounted) setState(() => _state ??= state);
    } on ApiRefusal {
      // The page offers Play, with nothing to resume.
    }
  }

  /// Reads the item, and with the first answer that has any, its parts. A reading that does not come is said on the
  /// page; a refusal of the token is passed on.
  Future<void> _readDetail() async {
    final asked = ++_detailsAsked;
    final ItemDetail detail;
    try {
      detail = await widget.api.item(widget.item.ref);
    } on ApiRefusal catch (e) {
      if (e.unauthorized) rethrow;
      if (mounted && asked == _detailsAsked) setState(() => _unread = e);
      return;
    }
    if (!mounted || asked != _detailsAsked) return;
    setState(() {
      _detail = detail;
      _unread = null;
    });
    if (_partsAsked == 0 && (detail.parts.isNotEmpty || widget.item.shape.structure == 'container')) {
      await _loadParts();
    }
  }

  Future<void> _loadMatches() async {
    final asked = ++_matchesAsked;
    try {
      final matches = await widget.api.matches(widget.item.ref);
      if (mounted && asked == _matchesAsked) setState(() => _matches = matches);
    } on ApiRefusal {
      if (mounted && asked == _matchesAsked) setState(() => _matches = null);
    }
  }

  /// Sends the person's choice, then reads the item and its matches again: a choice may change its title and pictures.
  Future<void> _choose(ItemMatch match, {String? key, bool none = false, bool again = false}) async {
    final messenger = ScaffoldMessenger.of(context);
    try {
      await widget.api.chooseMatch(widget.item.ref, provider: match.provider, key: key, none: none, again: again);
      messenger.showSnackBar(SnackBar(content: Text(again ? strings.matchAgain : strings.matchChosen)));
      if (mounted) await _readDetail();
      if (mounted) await _loadMatches();
    } on ApiRefusal catch (e) {
      messenger.showSnackBar(SnackBar(content: Text(failureWords(e))));
    }
  }

  Future<void> _loadParts() async {
    final asked = ++_partsAsked;
    try {
      final parts = await widget.api.parts(widget.item.ref);
      if (mounted && asked == _partsAsked) setState(() => _parts = parts);
    } on ApiRefusal {
      // What was read before stays.
      if (mounted && asked == _partsAsked) setState(() => _parts ??= const []);
    }
  }

  /// The item as its page knows it: the node's fresh copy, with the person's state the listing carried or this page
  /// wrote.
  Item get _item {
    final fresh = _detail?.item;
    final state = _state ?? widget.item.state;
    if (fresh == null || fresh.ref.isEmpty) return widget.item.listed(state: state);
    return fresh.listed(values: widget.item.values, state: state);
  }

  /// After the item was hidden or shown again: the person's state as the node kept it, or the node's copy read again.
  Future<void> _hidden(HideChoice done, UserState? state) async {
    if (state != null) {
      setState(() => _state = state);
      return;
    }
    await _readDetail();
  }

  Future<void> _open(Item other, {List<Item> among = const []}) async {
    final open = widget.onOpen;
    if (open != null) {
      await open(other, among: among);
    } else if (showsStill(other)) {
      await _play(other, among: among);
    } else {
      await Navigator.of(context).push(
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
    }
    if (mounted && _parts != null) await _loadParts();
  }

  /// Plays a container's first member not finished: a container among them opens its own page.
  Future<void> _playMembers(List<Item> members) async {
    final first = firstToPlay(members);
    if (first == null) return;
    first.shape.structure == 'container' ? await _open(first, among: members) : await _play(first, among: members);
  }

  Future<void> _play(Item item, {Chapter? chapter, List<Item> among = const []}) async {
    final chapters = item.ref == widget.item.ref ? (_detail?.chapters ?? const <Chapter>[]) : const <Chapter>[];
    final play = widget.onPlay;
    if (play != null) {
      await play(chapter == null ? item : atChapter(item, chapter), chapters: chapters, among: among);
      if (mounted && _parts != null) await _loadParts();
      return;
    }
    await Navigator.of(context).push(
      MaterialPageRoute<void>(
        fullscreenDialog: true,
        builder: (_) => DeferredPage(
          part: _playerPart,
          builder: (_) => player.PlayerPage(
            item: chapter == null ? item : atChapter(item, chapter),
            api: widget.api,
            registry: widget.registry,
            chapters: chapters,
            set: among,
          ),
        ),
      ),
    );
    if (mounted && _parts != null) await _loadParts();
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
      messenger.showSnackBar(SnackBar(content: Text(failureWords(e))));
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
    final parts = _parts == null
        ? null
        : [
            for (final p in _parts!)
              if (_written[p.ref] case final UserState state) p.listed(state: state) else p,
          ];
    final layout = LayoutClass.at(context);
    final compact = layout == LayoutClass.compact;
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final size = MediaQuery.sizeOf(context);
    final backdropHeight = compact ? (size.width * 0.72).clamp(220.0, 420.0) : (size.height * 0.5).clamp(300.0, 520.0);
    final aspect = cardAspect(kind?.card);
    final posterWidth = compact ? 112.0 : (layout == LayoutClass.medium ? 160.0 : 200.0);
    final summary = values.where((v) => v.facet == 'summary').map((v) => v.shown).firstOrNull ?? '';
    final people = detail?.people ?? const <Credit>[];
    final notices = detail?.notices ?? const <String>[];
    final media = detail?.media ?? const MediaInfo();
    final matches = _matches;
    final unread = _unread;
    final choices = [
      for (final m in matches?.matches ?? const <ItemMatch>[])
        if (m.pending && m.candidates.isNotEmpty) m,
    ];
    final container = item.shape.structure == 'container';
    final pad = compact ? 16.0 : 40.0;
    final offers = _offers;
    // Known once the node said what it plays it with; a container plays once its members are read.
    final bool? playable = container
        ? parts?.isNotEmpty
        : (widget.registry.fitting(item).isNotEmpty ? true : offers?.isNotEmpty);
    final what = [kind?.title ?? item.itemKind, ?item.format].join(' · ');
    final why = container ? strings.nothingInside : widget.registry.whyNot(item);
    if (container && parts != null && parts.isNotEmpty && parts.every(showsStill)) {
      return _StillGrid(
        title: item.title ?? strings.untitled,
        stills: parts,
        api: widget.api,
        catalog: catalog,
        onOpen: _open,
      );
    }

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
              Row(
                children: [
                  Flexible(
                    child: Text(
                      (kind?.title ?? item.itemKind).toUpperCase(),
                      overflow: TextOverflow.ellipsis,
                      style: theme.textTheme.labelMedium?.copyWith(color: scheme.primary, letterSpacing: 1.4),
                    ),
                  ),
                  if (item.outOfSight) ...[const SizedBox(width: 8), const HiddenMark(key: ValueKey('item-hidden'))],
                ],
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
              if (media.badges.isNotEmpty) ...[
                const SizedBox(height: 8),
                MediaBadges(key: const ValueKey('item-badges'), badges: media.badges),
              ],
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
        if (playable == true)
          FilledButton.icon(
            key: const ValueKey('item-play'),
            onPressed: () => container ? _playMembers(parts!) : _play(item),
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

    final cannot = playable == false
        ? Text(
            strings.cannotPlay(what, why),
            key: const ValueKey('item-cannot-play'),
            style: theme.textTheme.bodyMedium?.copyWith(color: scheme.onSurfaceVariant),
          )
        : null;

    return Scaffold(
      extendBodyBehindAppBar: true,
      appBar: AppBar(
        backgroundColor: Colors.transparent,
        actions: [
          if (widget.onSearch != null)
            IconButton(tooltip: strings.search, icon: const Icon(Icons.search), onPressed: widget.onSearch),
          ItemMenuButton(item: item, api: widget.api, forEveryone: matches?.mayChoose ?? false, onChanged: _hidden),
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
                      // A node that did not give the item has not said what plays it either.
                      if (unread != null) ...[
                        const SizedBox(height: 8),
                        FailedLine(
                          words:
                              '${detail == null ? strings.didNotLoad : strings.notReadAgain} ${failureWords(unread)}',
                          onRetry: _load,
                        ),
                      ] else if (cannot != null) ...[
                        const SizedBox(height: 8),
                        cannot,
                      ],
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
          if (container && parts != null && parts.isNotEmpty) ...[
            _heading(strings.partsCount(parts.length), pad, theme),
            SliverPadding(
              padding: EdgeInsets.symmetric(horizontal: pad),
              sliver: SliverToBoxAdapter(
                child: CardWrap(
                  items: parts,
                  catalog: catalog,
                  api: widget.api,
                  onOpen: (m) => _open(m, among: parts),
                  onPlay: (m) => _play(m, among: parts),
                ),
              ),
            ),
            const SliverToBoxAdapter(child: SizedBox(height: 16)),
          ],
          if (!container && parts != null && parts.isNotEmpty) ...[
            _heading('${strings.parts}  ·  ${strings.partsCount(parts.length)}', pad, theme),
            SliverPadding(
              padding: EdgeInsets.symmetric(horizontal: pad - 8),
              sliver: SliverList.list(
                children: [
                  for (var i = 0; i < parts.length; i++)
                    PartRow(
                      index: i,
                      part: parts[i],
                      api: widget.api,
                      catalog: catalog,
                      onOpen: (p) => _open(p, among: parts),
                      onPlay: playable == true ? (p) => _play(p, among: parts) : null,
                    ),
                ],
              ),
            ),
          ],
          if (people.isNotEmpty) ...[
            _heading(strings.people, pad, theme),
            SliverToBoxAdapter(
              child: PeopleStrip(people: people, padding: pad),
            ),
            const SliverToBoxAdapter(child: SizedBox(height: 16)),
          ],
          if (choices.isNotEmpty) ...[
            _heading(strings.isThis, pad, theme),
            for (final match in choices)
              SliverPadding(
                padding: EdgeInsets.symmetric(horizontal: pad),
                sliver: SliverToBoxAdapter(
                  child: MatchChooser(
                    item: item,
                    match: match,
                    api: widget.api,
                    mayChoose: matches?.mayChoose ?? false,
                    onChoose: (key) => _choose(match, key: key),
                    onNone: () => _choose(match, none: true),
                  ),
                ),
              ),
            const SliverToBoxAdapter(child: SizedBox(height: 16)),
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
          if (!media.isEmpty) ...[
            _heading(strings.mediaInfo, pad, theme),
            SliverPadding(
              padding: EdgeInsets.symmetric(horizontal: pad),
              sliver: SliverToBoxAdapter(
                child: MediaInfoPart(key: const ValueKey('item-media'), media: media, compact: compact),
              ),
            ),
          ],
          if (matches != null && matches.mayChoose)
            for (final match in matches.matches.where((m) => !m.pending))
              SliverPadding(
                padding: EdgeInsets.fromLTRB(pad, 8, pad, 0),
                sliver: SliverToBoxAdapter(
                  child: MatchLine(match: match, onAgain: () => _choose(match, again: true)),
                ),
              ),
          if (notices.isNotEmpty)
            SliverPadding(
              padding: EdgeInsets.fromLTRB(pad, 16, pad, 0),
              sliver: SliverToBoxAdapter(
                child: Text(
                  notices.join('\n'),
                  key: const ValueKey('item-notices'),
                  style: theme.textTheme.bodySmall?.copyWith(color: scheme.onSurfaceVariant),
                ),
              ),
            ),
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

/// The people an item's metadata names, as a strip: each name over what they did or whom they played.
class PeopleStrip extends StatelessWidget {
  const PeopleStrip({super.key, required this.people, this.padding = 16});

  final List<Credit> people;
  final double padding;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    return SizedBox(
      height: 96,
      child: ListView.separated(
        key: const ValueKey('item-people'),
        scrollDirection: Axis.horizontal,
        padding: EdgeInsets.symmetric(horizontal: padding),
        itemCount: people.length,
        separatorBuilder: (_, _) => const SizedBox(width: 10),
        itemBuilder: (context, i) {
          final p = people[i];
          final initials = p.name.split(' ').where((w) => w.isNotEmpty).take(2).map((w) => w[0].toUpperCase()).join();
          return SizedBox(
            width: 132,
            child: Column(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                CircleAvatar(
                  radius: 20,
                  backgroundColor: scheme.secondaryContainer,
                  child: Text(initials, style: theme.textTheme.labelLarge),
                ),
                const SizedBox(height: 6),
                Text(p.name, maxLines: 1, overflow: TextOverflow.ellipsis, style: theme.textTheme.bodyMedium),
                Text(
                  p.character ?? strings.creditRole(p.role),
                  maxLines: 1,
                  overflow: TextOverflow.ellipsis,
                  style: theme.textTheme.bodySmall?.copyWith(color: scheme.onSurfaceVariant),
                ),
              ],
            ),
          );
        },
      ),
    );
  }
}

/// A lookup's candidates for an item a person has to choose for: each with its picture, title, year and how sure the
/// lookup is, to pick one, or none of them. Without the right to change metadata they are shown, not offered.
class MatchChooser extends StatelessWidget {
  const MatchChooser({
    super.key,
    required this.item,
    required this.match,
    required this.api,
    required this.mayChoose,
    required this.onChoose,
    required this.onNone,
  });

  final Item item;
  final ItemMatch match;
  final AreytoApi api;
  final bool mayChoose;
  final ValueChanged<String> onChoose;
  final VoidCallback onNone;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final scheme = theme.colorScheme;
    final muted = theme.textTheme.bodySmall?.copyWith(color: scheme.onSurfaceVariant);
    final ratio = MediaQuery.maybeDevicePixelRatioOf(context) ?? 1;
    return Column(
      key: ValueKey('match:${match.provider}'),
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Text(strings.foundBy(match.provider), style: muted),
        const SizedBox(height: 8),
        SizedBox(
          height: 264,
          child: ListView.separated(
            scrollDirection: Axis.horizontal,
            itemCount: match.candidates.length,
            separatorBuilder: (_, _) => const SizedBox(width: 12),
            itemBuilder: (context, i) {
              final c = match.candidates[i];
              return SizedBox(
                width: 112,
                child: InkWell(
                  key: ValueKey('candidate:${match.provider}:$i'),
                  borderRadius: BorderRadius.circular(8),
                  onTap: mayChoose ? () => onChoose(c.key) : null,
                  child: Column(
                    crossAxisAlignment: CrossAxisAlignment.start,
                    children: [
                      AspectRatio(
                        aspectRatio: 2 / 3,
                        child: ClipRRect(
                          borderRadius: BorderRadius.circular(8),
                          child: Stack(
                            fit: StackFit.expand,
                            children: [
                              KindTile(item: item, iconSize: 24),
                              if (c.pictured)
                                Image.network(
                                  api.candidatePictureUrl(item.ref, match.provider, i, edge: artEdgeFor(168 * ratio)),
                                  headers: api.headers,
                                  fit: BoxFit.cover,
                                  errorBuilder: (_, _, _) => const SizedBox.shrink(),
                                ),
                            ],
                          ),
                        ),
                      ),
                      const SizedBox(height: 6),
                      Text(c.title, maxLines: 2, overflow: TextOverflow.ellipsis, style: theme.textTheme.bodyMedium),
                      Text([if (c.year != null) '${c.year}', strings.sure(c.confidence)].join('  ·  '), style: muted),
                    ],
                  ),
                ),
              );
            },
          ),
        ),
        if (mayChoose)
          Padding(
            padding: const EdgeInsets.only(top: 4),
            child: TextButton(
              key: ValueKey('match-none:${match.provider}'),
              onPressed: onNone,
              child: Text(strings.noneOfThese),
            ),
          ),
      ],
    );
  }
}

/// A lookup's answer in one line, for a person who may change it: what it was matched to (or that it was declined),
/// and a search again.
class MatchLine extends StatelessWidget {
  const MatchLine({super.key, required this.match, required this.onAgain});

  final ItemMatch match;
  final VoidCallback onAgain;

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final muted = theme.textTheme.bodySmall?.copyWith(color: theme.colorScheme.onSurfaceVariant);
    final chosen = match.chosen;
    final said = switch (match.state) {
      'linked' => strings.matchedAs(match.provider, chosen == null ? match.key : chosen.title, chosen?.year),
      'declined' => strings.matchDeclined(match.provider),
      _ => strings.matchSearching(match.provider),
    };
    return Row(
      key: ValueKey('match-line:${match.provider}'),
      children: [
        Expanded(child: Text(said, style: muted)),
        if (match.state != 'search')
          TextButton(
            key: ValueKey('match-again:${match.provider}'),
            onPressed: onAgain,
            child: Text(strings.searchAgain),
          ),
      ],
    );
  }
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

/// The chapters as a strip of cards to jump to: the chapter's picture, else the item's dimmed under its number, and its
/// title and start.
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
          final numbered = Stack(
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
                  style: theme.textTheme.displaySmall?.copyWith(fontWeight: FontWeight.w800, color: scheme.onSurface),
                ),
              ),
            ],
          );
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
                          if (c.art case final int place)
                            ChapterArt(item: item, api: api, place: place, fallback: numbered)
                          else
                            numbered,
                          if (start != null || unit != null)
                            Positioned(
                              right: 6,
                              bottom: 6,
                              child: DecoratedBox(
                                // Read over any picture.
                                decoration: BoxDecoration(
                                  color: scheme.surface.withValues(alpha: 0.75),
                                  borderRadius: BorderRadius.circular(4),
                                ),
                                child: Padding(
                                  padding: const EdgeInsets.symmetric(horizontal: 5, vertical: 1),
                                  child: Text(
                                    start != null ? clockText(start) : '${unit! + 1}',
                                    style: theme.textTheme.labelMedium,
                                  ),
                                ),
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

/// Every facet value with its facet's title, each said once whoever said it, less what the page's head shows already
/// (its title and summary); a value a person set says so.
class FacetTable extends StatelessWidget {
  const FacetTable({super.key, required this.values, required this.catalog});

  final List<FacetValue> values;
  final Catalog catalog;

  static Iterable<FacetValue> _once(List<FacetValue> values) {
    final seen = <(String, String)>{};
    return [
      for (final v in values)
        if (v.facet != 'summary' && v.facet != 'title' && v.shown.isNotEmpty && seen.add((v.facet, v.shown))) v,
    ];
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final muted = theme.textTheme.bodySmall?.copyWith(color: theme.colorScheme.onSurfaceVariant);
    return Column(
      children: [
        for (final v in _once(values))
          Padding(
            padding: const EdgeInsets.symmetric(horizontal: 8, vertical: 6),
            child: Row(
              crossAxisAlignment: CrossAxisAlignment.start,
              children: [
                SizedBox(width: 140, child: Text(catalog.facetTitle(v.facet), style: muted)),
                Expanded(child: Text(v.shown)),
                if (v.source?.startsWith('person:') ?? false) Text(strings.setByPerson, style: muted),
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

/// A container whose members are all stills: their grid under its title, each opening the still viewer among them.
class _StillGrid extends StatelessWidget {
  const _StillGrid({
    required this.title,
    required this.stills,
    required this.api,
    required this.catalog,
    required this.onOpen,
  });

  final String title;
  final List<Item> stills;
  final AreytoApi api;
  final Catalog catalog;
  final Future<void> Function(Item item, {List<Item> among}) onOpen;

  @override
  Widget build(BuildContext context) => Scaffold(
    appBar: AppBar(title: Text(title, maxLines: 1, overflow: TextOverflow.ellipsis)),
    body: CardView(
      key: const ValueKey('still-grid'),
      items: stills,
      catalog: catalog,
      api: api,
      onOpen: (i) => onOpen(i, among: stills),
    ),
  );
}
