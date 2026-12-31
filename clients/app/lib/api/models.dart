// The models the node answers, read from the plain Dart tree Guatiao's wire decoding gives (maps keyed by the
// server's field names, an absent `Option` left out, bytes as a `Uint8List`). Each mirrors one server model; the words
// in them (shapes, card shapes, outputs) are the server's vocabularies, compared as written.

import 'dart:typed_data';

/// Reads one answer's map, tolerating an absent key as the server's `Option` does.
extension type const Fields(Map<String, Object?> map) {
  /// The map [value] is, or an empty one.
  factory Fields.of(Object? value) => Fields(value is Map ? value.cast<String, Object?>() : const {});

  String text(String key, [String fallback = '']) {
    final v = map[key];
    return v is String ? v : fallback;
  }

  String? maybeText(String key) {
    final v = map[key];
    return v is String ? v : null;
  }

  int integer(String key, [int fallback = 0]) {
    final v = map[key];
    return v is int ? v : (v is num ? v.toInt() : fallback);
  }

  int? maybeInteger(String key) {
    final v = map[key];
    return v is num ? v.toInt() : null;
  }

  double number(String key, [double fallback = 0]) {
    final v = map[key];
    return v is num ? v.toDouble() : fallback;
  }

  bool flag(String key) => map[key] == true;

  List<T> list<T>(String key, T Function(Object? value) read) {
    final v = map[key];
    return v is List ? [for (final e in v) read(e)] : <T>[];
  }

  List<String> texts(String key) => list(key, (v) => v is String ? v : '$v');

  Fields? maybe(String key) => map[key] is Map ? Fields.of(map[key]) : null;
}

/// Where an item's icon comes from: a named symbol, a picture of its own, or neither (the generic icon).
class IconRef {
  const IconRef({this.symbol, this.artUrl});

  factory IconRef.of(Object? value) {
    final f = Fields.of(value);
    return IconRef(symbol: f.maybeText('symbol'), artUrl: f.maybe('art')?.maybeText('url'));
  }

  final String? symbol;
  final String? artUrl;
}

/// One unit's flags in a sequence: a page drawn across a spread, a cover, a blank.
class UnitFlags {
  const UnitFlags({required this.index, this.double = false, this.cover = false, this.blank = false});

  factory UnitFlags.of(Object? value) {
    final f = Fields.of(value);
    return UnitFlags(
      index: f.integer('index'),
      double: f.flag('double'),
      cover: f.flag('cover'),
      blank: f.flag('blank'),
    );
  }

  final int index;
  final bool double;
  final bool cover;
  final bool blank;
}

/// How a sequence reads: its units, direction and spreads.
class SequenceShape {
  const SequenceShape({
    required this.count,
    this.unit = 'page',
    this.direction = 'ltr',
    this.spreads = 'none',
    this.units = const [],
    this.start = 0,
  });

  factory SequenceShape.of(Object? value) {
    final f = Fields.of(value);
    return SequenceShape(
      count: f.integer('count'),
      unit: f.text('unit', 'page'),
      direction: f.text('direction', 'ltr'),
      spreads: f.text('spreads', 'none'),
      units: f.list('units', UnitFlags.of),
      start: f.integer('start'),
    );
  }

  final int count;
  final String unit;
  final String direction;
  final String spreads;
  final List<UnitFlags> units;
  final int start;

  UnitFlags flags(int index) => units.firstWhere((u) => u.index == index, orElse: () => UnitFlags(index: index));
}

/// A stream's clock and length.
class StreamShape {
  const StreamShape({this.clock = 'media', this.durationMs});

  factory StreamShape.of(Object? value) {
    final f = Fields.of(value);
    return StreamShape(clock: f.text('clock', 'media'), durationMs: f.maybeInteger('duration_ms'));
  }

  final String clock;
  final int? durationMs;
}

/// The facets every item has that decide how it is presented.
class Shape {
  const Shape({required this.temporality, required this.structure, this.sequence, this.stream});

  factory Shape.of(Object? value) {
    final f = Fields.of(value);
    return Shape(
      temporality: f.text('temporality', 'static'),
      structure: f.text('structure', 'single'),
      sequence: f.maybe('sequence') == null ? null : SequenceShape.of(f.map['sequence']),
      stream: f.maybe('stream') == null ? null : StreamShape.of(f.map['stream']),
    );
  }

  final String temporality;
  final String structure;
  final SequenceShape? sequence;
  final StreamShape? stream;

  bool get live => temporality == 'live';
}

/// An item or a part as the node answers it, with the ref a path names it by.
class Item {
  const Item({
    required this.ref,
    required this.id,
    required this.contentType,
    required this.itemKind,
    required this.shape,
    this.title,
    this.format,
    this.parent,
    this.icon = const IconRef(),
    this.values = const [],
    this.state,
    this.art = const [],
    this.visibility = 'shown',
    this.outOfView,
  });

  factory Item.of(Object? value) {
    final f = Fields.of(value);
    return Item(
      ref: f.text('ref'),
      id: f.text('id'),
      contentType: f.text('content_type'),
      itemKind: f.text('item_kind'),
      shape: Shape.of(f.map['shape']),
      title: f.maybeText('title'),
      format: f.maybeText('format'),
      parent: f.maybeText('parent'),
      icon: IconRef.of(f.map['icon']),
      values: f.list('values', FacetValue.of),
      state: f.maybe('state') == null ? null : UserState.of(f.map['state']),
      art: f.texts('art'),
      visibility: f.maybe('visibility')?.text('word', 'shown') ?? 'shown',
      outOfView: f.maybeText('out_of_view'),
    );
  }

  /// This item with [values] and [state] in place of its own.
  Item listed({List<FacetValue>? values, UserState? state}) => Item(
    ref: ref,
    id: id,
    contentType: contentType,
    itemKind: itemKind,
    shape: shape,
    title: title,
    format: format,
    parent: parent,
    icon: icon,
    values: values ?? this.values,
    state: state ?? this.state,
    art: art,
    visibility: visibility,
    outOfView: outOfView,
  );

  final String ref;
  final String id;
  final String contentType;
  final String itemKind;
  final Shape shape;
  final String? title;
  final String? format;
  final String? parent;
  final IconRef icon;

  /// As a page lists it: its values of the facets its kind shows as list columns.
  final List<FacetValue> values;

  /// As a page lists it: the asking person's own state of it, `null` when they have none.
  final UserState? state;

  /// The roles of the pictures the node has of it (`poster`, `cover`, `backdrop`, `still`, `thumb`); none when it has none.
  final List<String> art;

  /// Its own visibility for everyone: `shown`, `hidden`, `temporary`, or a word a later node knows.
  final String visibility;

  /// What keeps it out of view for everyone (its own visibility's word, or that of something it is in); `null` while
  /// it is in view. Out of view is tidiness: it is listed only when asked for.
  final String? outOfView;

  /// Whether it is out of view for everyone.
  bool get hiddenForEveryone => outOfView != null;

  /// Whether the asking person hid it for themselves.
  bool get hiddenForMe => state?.hidden ?? false;

  /// Whether it is out of the asking person's view, for either reason.
  bool get outOfSight => hiddenForEveryone || hiddenForMe;

  /// The first of [roles] it has a picture in, in their order.
  String? artIn(List<String> roles) {
    for (final r in roles) {
      if (art.contains(r)) return r;
    }
    return null;
  }

  /// Whether the person has begun it and not reached its end.
  bool get inProgress {
    final p = progress;
    final s = state;
    if (s == null) return false;
    if (p != null) return p > 0.01 && p < 0.97;
    return (s.positionMs ?? 0) > 0 || (s.unit ?? 0) > 0;
  }

  /// The shown values of [facet], joined.
  String valueOf(String facet) =>
      values.where((v) => v.facet == facet).map((v) => v.shown).where((s) => s.isNotEmpty).join(', ');

  /// How far the person is through it, 0 to 1: their time over its length, or the unit they reached over the
  /// sequence's count; `null` when either is unknown.
  double? get progress {
    final s = state;
    if (s == null) return null;
    final length = shape.stream?.durationMs;
    final at = s.positionMs;
    if (at != null && length != null && length > 0) return (at / length).clamp(0.0, 1.0);
    final count = shape.sequence?.count;
    final unit = s.unit;
    if (unit != null && count != null && count > 0) return ((unit + 1) / count).clamp(0.0, 1.0);
    return null;
  }
}

/// A person's own state of an item: where they stopped (a time or a unit), how often they finished it, whether it is
/// a favourite, their rating, whether they hid it. The node keeps it whole: a write sends every field.
class UserState {
  const UserState({
    this.positionMs,
    this.unit,
    this.played = 0,
    this.lastPlayed,
    this.favourite = false,
    this.rating,
    this.hidden = false,
  });

  factory UserState.of(Object? value) {
    final f = Fields.of(value);
    return UserState(
      positionMs: f.maybeInteger('position_ms'),
      unit: f.maybeInteger('unit'),
      played: f.integer('played'),
      lastPlayed: f.maybeText('last_played'),
      favourite: f.flag('favourite'),
      rating: f.maybeInteger('rating'),
      hidden: f.flag('hidden'),
    );
  }

  final int? positionMs;
  final int? unit;
  final int played;

  /// An RFC 3339 instant, as the node wrote it.
  final String? lastPlayed;
  final bool favourite;
  final int? rating;
  final bool hidden;

  /// This state with the person's place moved.
  UserState at({int? positionMs, int? unit}) => UserState(
    positionMs: positionMs ?? this.positionMs,
    unit: unit ?? this.unit,
    played: played,
    lastPlayed: lastPlayed,
    favourite: favourite,
    rating: rating,
    hidden: hidden,
  );
}

/// How many items of a result hold one value of a facet.
class FacetCount {
  const FacetCount({required this.facet, required this.value, required this.count});

  factory FacetCount.of(Object? value) {
    final f = Fields.of(value);
    return FacetCount(facet: f.text('facet'), value: f.text('value'), count: f.integer('count'));
  }

  final String facet;
  final String value;
  final int count;
}

/// A page of a query's items, the facet counts of the whole result and the views it fills.
class ItemsPage {
  const ItemsPage({required this.total, required this.items, this.counts = const [], this.views = const []});

  factory ItemsPage.of(Object? value) {
    final f = Fields.of(value);
    return ItemsPage(
      total: f.integer('total'),
      items: f.list('items', Item.of),
      counts: f.list('counts', FacetCount.of),
      views: f.texts('views'),
    );
  }

  final int total;
  final List<Item> items;
  final List<FacetCount> counts;
  final List<String> views;
}

/// One facet value an item holds, with where it came from.
class FacetValue {
  const FacetValue({required this.facet, required this.value, this.source});

  factory FacetValue.of(Object? value) {
    final f = Fields.of(value);
    return FacetValue(facet: f.text('facet'), value: f.map['value'], source: f.maybeText('source'));
  }

  final String facet;
  final Object? value;
  final String? source;

  /// The value as one line of text.
  String get shown => switch (value) {
    null => '',
    final List<Object?> l => l.join(', '),
    final Object v => '$v',
  };
}

/// A slice of an item, in the kinds of slice its type makes: a time range (`START_MS-END_MS`), a range of units
/// (`FIRST-LAST`, from zero).
class Selector {
  const Selector({required this.kind, required this.value});

  factory Selector.of(Object? value) {
    final f = Fields.of(value);
    return Selector(kind: f.text('kind'), value: f.text('value'));
  }

  final String kind;
  final String value;

  /// The kind of a time range.
  static const String time = 'time';

  /// The kind of a range of units.
  static const String units = 'units';

  (int, int?)? get _range {
    final cut = value.indexOf('-');
    if (cut < 0) {
      final one = int.tryParse(value.trim());
      return one == null ? null : (one, one);
    }
    final from = int.tryParse(value.substring(0, cut).trim());
    if (from == null) return null;
    return (from, int.tryParse(value.substring(cut + 1).trim()));
  }

  /// Where a time range starts; `null` for any other kind.
  Duration? get start => kind == time && _range != null ? Duration(milliseconds: _range!.$1) : null;

  /// Where a time range ends, `null` when it runs to the end or is not one.
  Duration? get end => switch (kind == time ? _range : null) {
    (_, final int to) => Duration(milliseconds: to),
    _ => null,
  };

  /// The first unit of a range of units; `null` for any other kind.
  int? get firstUnit => kind == units ? _range?.$1 : null;
}

/// A chapter of an item, in order: what it is called and the slice it is.
class Chapter {
  const Chapter({required this.title, required this.selector, this.art});

  factory Chapter.of(Object? value, {int? art}) {
    final f = Fields.of(value);
    return Chapter(title: f.text('title'), selector: Selector.of(f.map['selector']), art: art);
  }

  final String title;
  final Selector selector;

  /// Its place among its item's chapters, from 0, by which its picture is asked for; null when it can have none.
  final int? art;
}

/// An item with its facet values, parts and chapters.
class ItemDetail {
  const ItemDetail({
    required this.item,
    this.values = const [],
    this.parts = const [],
    this.chapters = const [],
    this.people = const [],
    this.notices = const [],
    this.media = const MediaInfo(),
  });

  factory ItemDetail.of(Object? value) {
    final f = Fields.of(value);
    final pictured = f.flag('chapter_art');
    var place = 0;
    return ItemDetail(
      item: Item.of(f.map['item']),
      values: f.list('values', FacetValue.of),
      parts: f.list('parts', (p) => Fields.of(p).text('ref')),
      chapters: f.list('chapters', (c) => Chapter.of(c, art: pictured ? place++ : null)),
      people: f.list('people', Credit.of),
      notices: f.list('notices', (n) => Fields.of(n).text('text')).where((t) => t.isNotEmpty).toList(),
      media: MediaInfo.of(f.map['media']),
    );
  }

  final Item item;
  final List<FacetValue> values;
  final List<String> parts;

  /// Its chapters in order; none when it has none.
  final List<Chapter> chapters;

  /// The people its metadata names, in its order.
  final List<Credit> people;

  /// What the services its metadata came from ask to be shown beside it.
  final List<String> notices;

  /// What its file is made of.
  final MediaInfo media;

  String valueOf(String facet) =>
      values.where((v) => v.facet == facet).map((v) => v.shown).where((s) => s.isNotEmpty).join(', ');
}

/// A person an item's metadata names: their name, what they did (a facet id: `actor`, `director`) and whom they played.
class Credit {
  const Credit({required this.name, this.role = '', this.character});

  factory Credit.of(Object? value) {
    final f = Fields.of(value);
    return Credit(name: f.text('name'), role: f.text('role'), character: f.maybeText('character'));
  }

  final String name;
  final String role;
  final String? character;
}

/// One thing a lookup found that an item may be: what it is called, its year, and how sure the lookup is.
class MatchCandidate {
  const MatchCandidate({
    required this.key,
    required this.title,
    this.year,
    this.confidence = 0,
    this.summary,
    this.pictured = false,
  });

  factory MatchCandidate.of(Object? value) {
    final f = Fields.of(value);
    final detail = f.maybe('detail');
    return MatchCandidate(
      key: f.text('key'),
      title: f.text('title'),
      year: f.maybeInteger('year'),
      confidence: f.integer('confidence'),
      summary: detail?.maybeText('summary'),
      pictured: f.list('artwork', (a) => a).isNotEmpty,
    );
  }

  final String key;
  final String title;
  final int? year;
  final int confidence;
  final String? summary;

  /// Whether it has a picture to choose by.
  final bool pictured;
}

/// What one lookup provider says an item is: linked to one of its candidates, waiting for a person to choose, or
/// declined.
class ItemMatch {
  const ItemMatch({
    required this.provider,
    required this.state,
    this.key = '',
    this.locked = false,
    this.chosenBy = '',
    this.candidates = const [],
  });

  factory ItemMatch.of(Object? value) {
    final f = Fields.of(value);
    return ItemMatch(
      provider: f.text('provider'),
      state: f.text('state'),
      key: f.text('key'),
      locked: f.flag('locked'),
      chosenBy: f.text('chosen_by'),
      candidates: f.list('candidates', MatchCandidate.of),
    );
  }

  final String provider;

  /// `linked`, `pending`, `declined` or `search`.
  final String state;
  final String key;
  final bool locked;
  final String chosenBy;
  final List<MatchCandidate> candidates;

  bool get pending => state == 'pending';
  bool get linked => state == 'linked';

  /// The candidate it is linked to, when it is.
  MatchCandidate? get chosen => linked ? candidates.where((c) => c.key == key).firstOrNull : null;
}

/// An item's matches, and whether the asking person may choose among them.
class ItemMatches {
  const ItemMatches({this.matches = const [], this.mayChoose = false});

  factory ItemMatches.of(Object? value) {
    final f = Fields.of(value);
    return ItemMatches(matches: f.list('matches', ItemMatch.of), mayChoose: f.flag('may_choose'));
  }

  final List<ItemMatch> matches;
  final bool mayChoose;
}

/// A facet a content type declares: its id and the words to show for it.
class FacetDef {
  const FacetDef({required this.id, required this.title, this.hierarchical = false});

  factory FacetDef.of(Object? value) {
    final f = Fields.of(value);
    return FacetDef(id: f.text('id'), title: f.text('title', f.text('id')), hierarchical: f.flag('hierarchical'));
  }

  final String id;
  final String title;
  final bool hierarchical;
}

/// An item kind as its content type describes it: its card's shape and its list's columns.
class ItemKindInfo {
  const ItemKindInfo({
    required this.id,
    required this.title,
    this.card,
    this.listColumns = const [],
    this.detail = const [],
    this.icon,
  });

  factory ItemKindInfo.of(Object? value) {
    final f = Fields.of(value);
    return ItemKindInfo(
      id: f.text('id'),
      title: f.text('title', f.text('id')),
      card: f.maybeText('card'),
      listColumns: f.texts('list_columns'),
      detail: f.texts('detail'),
      icon: f.maybe('icon') == null ? null : IconRef.of(f.map['icon']),
    );
  }

  final String id;
  final String title;
  final String? card;
  final List<String> listColumns;

  /// The facets its page shows first, in order.
  final List<String> detail;
  final IconRef? icon;
}

/// What to show for the terms of a facet, by the whole value of each.
class FacetTerms {
  const FacetTerms({required this.facet, required this.labels});

  factory FacetTerms.of(Object? value) {
    final f = Fields.of(value);
    return FacetTerms(facet: f.text('facet'), labels: Map.fromEntries(f.list('terms', _label)));
  }

  static MapEntry<String, String> _label(Object? value) {
    final f = Fields.of(value);
    return MapEntry(f.text('id'), f.text('label', f.text('id')));
  }

  final String facet;
  final Map<String, String> labels;
}

/// A content type's description.
class ContentTypeInfo {
  const ContentTypeInfo({
    required this.id,
    required this.title,
    this.itemKinds = const [],
    this.facets = const [],
    this.terms = const [],
  });

  factory ContentTypeInfo.of(Object? value) {
    final f = Fields.of(value);
    return ContentTypeInfo(
      id: f.text('id'),
      title: f.text('title', f.text('id')),
      itemKinds: f.list('item_kinds', ItemKindInfo.of),
      facets: f.list('facets', FacetDef.of),
      terms: f.list('terms', FacetTerms.of),
    );
  }

  final String id;
  final String title;
  final List<ItemKindInfo> itemKinds;
  final List<FacetDef> facets;

  /// The names of its facets' terms, where they have any.
  final List<FacetTerms> terms;
}

/// Every content type the node knows, looked up by the ids an item carries.
class Catalog {
  const Catalog(this.types);

  factory Catalog.of(Object? value) => Catalog(Fields.of(value).list('types', ContentTypeInfo.of));

  final List<ContentTypeInfo> types;

  ItemKindInfo? kindOf(Item item) {
    for (final t in types) {
      if (t.id != item.contentType) continue;
      for (final k in t.itemKinds) {
        if (k.id == item.itemKind) return k;
      }
    }
    return null;
  }

  /// A facet's title, from whichever type declares it; its id when none does.
  String facetTitle(String facet) {
    for (final t in types) {
      for (final d in t.facets) {
        if (d.id == facet) return d.title;
      }
    }
    final words = facet.replaceAll('_', ' ');
    return words.isEmpty ? facet : words[0].toUpperCase() + words.substring(1);
  }

  /// The name of a facet's term, from whichever type gives it one.
  String? termLabel(String facet, String term) {
    for (final t in types) {
      for (final n in t.terms) {
        final label = n.facet == facet ? n.labels[term] : null;
        if (label != null) return label;
      }
    }
    return null;
  }

  /// A value as shown: its term's name, else the value itself.
  String shown(FacetValue value) => termLabel(value.facet, value.shown) ?? value.shown;

  /// The values of [facet] among [values] as shown, joined.
  String shownOf(String facet, List<FacetValue> values) =>
      values.where((v) => v.facet == facet).map(shown).where((s) => s.isNotEmpty).join(', ');

  bool hierarchical(String facet) => types.any((t) => t.facets.any((d) => d.id == facet && d.hierarchical));
}

/// A cell of the map's grid with the places in it.
class Cluster {
  const Cluster({required this.count, required this.lat, required this.lon, this.x = 0, this.y = 0});

  factory Cluster.of(Object? value) {
    final f = Fields.of(value);
    return Cluster(
      count: f.integer('count'),
      lat: f.number('lat'),
      lon: f.number('lon'),
      x: f.integer('x'),
      y: f.integer('y'),
    );
  }

  final int count;
  final double lat;
  final double lon;
  final int x;
  final int y;
}

/// Traffic from one placed host to another, weighted by bytes.
class MapLine {
  const MapLine({
    required this.from,
    required this.to,
    required this.fromLat,
    required this.fromLon,
    required this.toLat,
    required this.toLon,
    this.bytes = 0,
  });

  factory MapLine.of(Object? value) {
    final f = Fields.of(value);
    final a = f.maybe('from_point') ?? const Fields({});
    final b = f.maybe('to_point') ?? const Fields({});
    return MapLine(
      from: f.text('from'),
      to: f.text('to'),
      fromLat: a.number('lat'),
      fromLon: a.number('lon'),
      toLat: b.number('lat'),
      toLon: b.number('lon'),
      bytes: f.integer('bytes'),
    );
  }

  final String from;
  final String to;
  final double fromLat;
  final double fromLon;
  final double toLat;
  final double toLon;
  final int bytes;
}

/// What the map draws for a query at one zoom.
class MapAnswer {
  const MapAnswer({required this.zoom, this.clusters = const [], this.lines = const []});

  factory MapAnswer.of(Object? value) {
    final f = Fields.of(value);
    return MapAnswer(
      zoom: f.integer('zoom'),
      clusters: f.list('clusters', Cluster.of),
      lines: f.list('lines', MapLine.of),
    );
  }

  final int zoom;
  final List<Cluster> clusters;
  final List<MapLine> lines;
}

/// One bucket of the timeline's histogram: a date of its unit and how many items have a time in it.
class Bucket {
  const Bucket({required this.label, required this.count});

  factory Bucket.of(Object? value) {
    final f = Fields.of(value);
    return Bucket(label: f.text('label'), count: f.integer('count'));
  }

  final String label;
  final int count;
}

/// The timeline's histogram in one unit.
class Timeline {
  const Timeline({required this.unit, this.buckets = const []});

  factory Timeline.of(Object? value) {
    final f = Fields.of(value);
    return Timeline(unit: f.text('unit'), buckets: f.list('buckets', Bucket.of));
  }

  final String unit;
  final List<Bucket> buckets;
}

/// An entity the graph draws.
class Entity {
  const Entity({required this.id, required this.type, required this.label});

  factory Entity.of(Object? value) {
    final f = Fields.of(value);
    return Entity(id: f.text('id'), type: f.text('type'), label: f.text('label', f.text('id')));
  }

  final String id;
  final String type;
  final String label;
}

/// A relation between two entities.
class Relation {
  const Relation({required this.from, required this.to, required this.kind, this.weight});

  factory Relation.of(Object? value) {
    final f = Fields.of(value);
    return Relation(
      from: f.text('from'),
      to: f.text('to'),
      kind: f.text('kind'),
      weight: f.map['weight'] is num ? (f.map['weight']! as num).toDouble() : null,
    );
  }

  final String from;
  final String to;
  final String kind;
  final double? weight;
}

/// The entities and relations of a query's items.
class Graph {
  const Graph({this.nodes = const [], this.edges = const []});

  factory Graph.of(Object? value) {
    final f = Fields.of(value);
    return Graph(nodes: f.list('nodes', Entity.of), edges: f.list('edges', Relation.of));
  }

  final List<Entity> nodes;
  final List<Relation> edges;
}

/// Whether a target plays an item at a destination.
class Fit {
  const Fit({this.plays = false, this.reason});

  /// The node says what a destination takes (`ask`) when it plays the item.
  factory Fit.of(Object? value) {
    final f = Fields.of(value);
    return Fit(plays: f.map['ask'] != null, reason: f.maybeText('reason'));
  }

  final bool plays;
  final String? reason;
}

/// A target of the node's that can take an item, at one destination.
class Offer {
  const Offer({
    required this.target,
    required this.title,
    required this.mode,
    this.destination = const Destination(),
    this.fit = const Fit(),
    this.needs = const [],
    this.output,
    this.notice,
  });

  factory Offer.of(Object? value) {
    final f = Fields.of(value);
    return Offer(
      target: f.text('target'),
      title: f.text('title', f.text('target')),
      mode: f.text('mode'),
      destination: Destination.of(f.map['destination']),
      fit: Fit.of(f.map['fit']),
      needs: f.texts('needs'),
      output: f.maybeText('output'),
      notice: f.maybeText('notice'),
    );
  }

  final String target;
  final String title;
  final String mode;
  final Destination destination;
  final Fit fit;
  final List<String> needs;

  /// What a `render` target draws (`records`, `pages`), when the node says; its offers do not name it yet.
  final String? output;

  /// The node's words on how it will play there when not as it is, or why nothing it makes is played there.
  final String? notice;
}

/// A place a target plays to, as the node describes it.
class Destination {
  const Destination({this.id = '', this.name = '', this.kind = '', this.model, this.shape, this.inUse = false});

  factory Destination.of(Object? value) {
    final f = Fields.of(value);
    final detail = f.maybe('detail') ?? const Fields({});
    return Destination(
      id: f.text('id'),
      name: f.text('name'),
      kind: f.text('kind'),
      model: detail.maybeText('model'),
      shape: detail.maybeText('shape'),
      inUse: detail.maybeText('busy_with')?.isNotEmpty ?? false,
    );
  }

  final String id;
  final String name;

  /// `receiver` for a device that plays for itself.
  final String kind;

  /// The device's model, when it says.
  final String? model;

  /// What it is made for, when it says: `screen`, `speaker`, `group` or another word.
  final String? shape;

  /// Whether something uses it now.
  final bool inUse;
}

/// One of the node's sessions that plays at a destination (`GET /api/v1/sessions`).
class TargetSession {
  const TargetSession({
    required this.session,
    required this.item,
    required this.target,
    this.destination = const Destination(),
    this.yours = true,
    this.state,
    this.age = Duration.zero,
  });

  factory TargetSession.of(Object? value) {
    final f = Fields.of(value);
    return TargetSession(
      session: f.text('session'),
      item: f.text('item'),
      target: f.text('target'),
      destination: Destination.of(f.map['destination']),
      yours: f.flag('yours'),
      state: f.maybe('state') == null ? null : TargetState.of(f.map['state']),
      age: Duration(milliseconds: f.integer('age_ms')),
    );
  }

  final String session;

  /// The ref of the item it plays.
  final String item;
  final String target;
  final Destination destination;

  /// Whether the asking person started it.
  final bool yours;

  /// Null before the target has said anything.
  final TargetState? state;

  /// How long ago the [state]'s position was so.
  final Duration age;

  /// Whether it is over: the node forgets it once it has said so.
  bool get over => state?.state == 'ended' || state?.state == 'failed';
}

/// How a session stands. A field the node does not say is null or empty here.
class TargetState {
  const TargetState({
    required this.state,
    this.positionMs,
    this.durationMs,
    this.rate,
    this.reason,
    this.volume,
    this.muted = false,
    this.can = const [],
    this.tracks = const [],
    this.away = false,
    this.live = false,
    this.liveMoves,
    this.behindMs,
    this.seekable,
  });

  factory TargetState.of(Object? value) {
    final f = Fields.of(value);
    final seekable = Fields.of(f.map['seekable']);
    final from = seekable.maybeInteger('start'), to = seekable.maybeInteger('end');
    return TargetState(
      state: f.text('state'),
      positionMs: f.maybeInteger('position_ms'),
      durationMs: f.maybeInteger('duration_ms'),
      rate: f.map['rate'] == null ? null : f.number('rate'),
      reason: f.maybeText('reason'),
      volume: f.maybeInteger('volume'),
      muted: f.flag('muted'),
      can: f.texts('can'),
      tracks: f.list('tracks', TargetTrack.of),
      away: f.flag('away'),
      live: f.flag('live'),
      liveMoves: f.map['live_moves'] as bool?,
      behindMs: f.maybeInteger('behind_ms'),
      seekable: from == null || to == null ? null : (fromMs: from, toMs: to),
    );
  }

  /// The node's word for it: `idle`, `starting`, `playing`, `waiting`, `paused`, `ended`, `failed` or `other`.
  final String state;
  final int? positionMs;
  final int? durationMs;
  final double? rate;
  final String? reason;

  /// In thousandths.
  final int? volume;
  final bool muted;

  /// The commands it takes now.
  final List<String> can;
  final List<TargetTrack> tracks;

  /// Whether the device stopped answering: the rest is what it said last.
  final bool away;

  /// Whether the item is live; [seekable] is then the part of it that can be gone back to.
  final bool live;

  /// Whether the beginning of a live item's [seekable] moves on with its end; null where not known.
  final bool? liveMoves;
  final int? behindMs;
  final ({int fromMs, int toMs})? seekable;
}

/// One track of what a session plays.
class TargetTrack {
  const TargetTrack({required this.id, required this.kind, this.language, this.title, this.chosen = false});

  factory TargetTrack.of(Object? value) {
    final f = Fields.of(value);
    return TargetTrack(
      id: f.text('id'),
      kind: f.text('kind'),
      language: f.maybeText('language'),
      title: f.maybeText('title'),
      chosen: f.flag('chosen'),
    );
  }

  final String id;

  /// The node's word for what it is.
  final String kind;
  final String? language;
  final String? title;
  final bool chosen;
}

/// Something the node gives of an item besides playing it, or instead (`GET /api/v1/items/{ref}/outputs`): its
/// format, where it is read and what the node says of it.
class OutputOffer {
  const OutputOffer({
    required this.provider,
    required this.key,
    required this.format,
    required this.path,
    this.units,
    this.beside,
    this.measures = const {},
  });

  factory OutputOffer.of(Object? value) {
    final f = Fields.of(value);
    return OutputOffer(
      provider: f.text('provider'),
      key: f.text('key'),
      format: f.text('format'),
      path: f.text('path'),
      units: f.maybeInteger('units'),
      beside: f.maybeText('beside'),
      measures: f.maybe('measures')?.map ?? const {},
    );
  }

  final String provider;

  /// The provider's own name for it, of this item.
  final String key;
  final String format;

  /// Where it is read ([AreytoApi.read]); for one given by unit, the first unit's, `unit=0`.
  final String path;

  /// How many units it has, when it is given by unit.
  final int? units;

  /// The name of the file it is, when it is one that lies with the item's.
  final String? beside;

  /// What the node says of it, by the provider's own measures.
  final Map<String, Object?> measures;
}

/// A ticket to read one item's bytes, and the URL that carries it.
class Ticket {
  const Ticket({required this.ticket, required this.url, this.seconds = 0});

  factory Ticket.of(Object? value) {
    final f = Fields.of(value);
    return Ticket(ticket: f.text('ticket'), url: f.text('url'), seconds: f.integer('seconds'));
  }

  final String ticket;
  final String url;
  final int seconds;
}

/// What a client asks of the node before it plays an item: the formats it plays, and what the person picked.
class PlaybackAsk {
  const PlaybackAsk({this.takes = const [], this.sound, this.maxHeight, this.maxRateKbps});

  /// The formats it plays, each a MIME type with every codec of it the client plays.
  final List<String> takes;

  /// The sound track wanted, by its place among the item's sound tracks; the item's default when null.
  final int? sound;

  /// The most lines of picture, and kilobits a second, wanted.
  final int? maxHeight;
  final int? maxRateKbps;

  Map<String, Object?> get body => {
    'takes': [
      for (final format in takes) {'format': format},
    ],
    if (maxHeight != null || maxRateKbps != null) 'limits': {'max_height': ?maxHeight, 'max_rate_kbps': ?maxRateKbps},
    if (sound != null) 'tracks': {'sound': sound},
  };
}

/// One size of a choice that holds several, which a player moves between as its link allows.
class PlaySize {
  const PlaySize({required this.height, required this.rateKbps, this.name});

  factory PlaySize.of(Object? value) {
    final f = Fields.of(value);
    final limits = Fields.of(f.map['limits']);
    return PlaySize(
      name: f.maybeText('name'),
      height: limits.integer('max_height'),
      rateKbps: limits.integer('max_rate_kbps'),
    );
  }

  /// What the node calls it; null for the item's own size.
  final String? name;

  /// Its lines of picture.
  final int height;

  /// The most it takes, in kilobits a second.
  final int rateKbps;

  @override
  bool operator ==(Object other) =>
      other is PlaySize && other.name == name && other.height == height && other.rateKbps == rateKbps;

  @override
  int get hashCode => Object.hash(name, height, rateKbps);
}

/// One way the node gives an item: as it is, or converted as it is watched.
class PlaybackChoice {
  const PlaybackChoice({
    required this.how,
    required this.format,
    required this.url,
    this.takes = false,
    this.changes = const [],
    this.sizes = const [],
    this.rateKbps,
  });

  factory PlaybackChoice.of(Object? value) {
    final f = Fields.of(value);
    return PlaybackChoice(
      how: f.text('how'),
      format: f.text('format'),
      url: f.text('url'),
      takes: f.flag('takes'),
      changes: f.texts('changes'),
      sizes: f.list('sizes', PlaySize.of),
      rateKbps: Fields.of(f.map['limits']).maybeInteger('max_rate_kbps'),
    );
  }

  final String how;
  final String format;
  final String url;

  /// Whether the client said it plays it.
  final bool takes;

  /// What differs from the item as it is, in words.
  final List<String> changes;

  /// The sizes it holds, the smallest first; empty for a choice of one.
  final List<PlaySize> sizes;

  /// The most it takes, in kilobits a second, when the node knows it.
  final int? rateKbps;

  bool get original => how == 'original';
}

/// What the node answers a [PlaybackAsk]: its choices, best first, the original always among them.
class Playback {
  const Playback({this.choices = const [], this.sounds = const [], this.width, this.height, this.why});

  factory Playback.of(Object? value) {
    final f = Fields.of(value);
    final tracks = Fields.of(f.map['item']).list('tracks', Fields.of);
    List<MediaTrack> of(String kind, String as) => [
      for (final t in tracks)
        if (t.text('kind') == kind)
          MediaTrack.of({...Fields.of(t.map['detail']).map, 'codec': t.maybeText('codec')}, kind: as),
    ];
    final coded = of('video', MediaTrack.picture).firstOrNull;
    return Playback(
      choices: f.list('choices', PlaybackChoice.of),
      sounds: of('audio', MediaTrack.sound),
      width: coded?.width,
      height: coded?.height,
      why: f.maybeText('why'),
    );
  }

  final List<PlaybackChoice> choices;

  /// The item's sound tracks, in the order [PlaybackAsk.sound] counts them.
  final List<MediaTrack> sounds;

  /// The size its picture is coded in, when known.
  final int? width;
  final int? height;

  /// Why none of the choices is one the client plays.
  final String? why;

  PlaybackChoice? get original => choices.where((c) => c.original).firstOrNull;
}

/// A tile set the node serves.
class TileSet {
  const TileSet({
    required this.set,
    required this.title,
    this.minZoom = 0,
    this.maxZoom = 18,
    this.attribution,
    this.copyright,
    this.offline = false,
  });

  factory TileSet.of(Object? value) {
    final f = Fields.of(value);
    return TileSet(
      set: f.text('set'),
      title: f.text('title', f.text('set')),
      minZoom: f.integer('min_zoom'),
      maxZoom: f.integer('max_zoom', 18),
      attribution: f.maybeText('attribution'),
      copyright: f.maybeText('copyright'),
      offline: f.flag('offline'),
    );
  }

  final String set;
  final String title;
  final int minZoom;
  final int maxZoom;

  /// The credit the map shows over the tiles.
  final String? attribution;

  /// Where the credit is spelled out in full, linked from it; none when the set gives none.
  final String? copyright;

  /// Whether its tiles come without the network.
  final bool offline;
}

/// A library: a named set of sources and the content types read from them.
class LibraryInfo {
  const LibraryInfo({required this.id, required this.name, this.contentTypes = const []});

  factory LibraryInfo.of(Object? value) {
    final f = Fields.of(value);
    return LibraryInfo(id: f.text('id'), name: f.text('name', f.text('id')), contentTypes: f.texts('content_types'));
  }

  final String id;
  final String name;
  final List<String> contentTypes;

  /// The query that holds this library's items.
  String get query => 'library:$id';
}

/// Who the node takes a request for (`GET /api/v1/account`): the account's name, rights and groups, where it is kept
/// (`password` or `key` on the node, or `directory`), what it proved itself with (`password`, `certificate`, `key`), and
/// the seconds its sign-in has left; none for a key.
class AccountInfo {
  const AccountInfo({
    required this.name,
    this.rights = const [],
    this.may = const [],
    this.groups = const [],
    this.kind = 'password',
    this.by = 'password',
    this.seconds,
  });

  factory AccountInfo.of(Object? value) {
    final f = Fields.of(value);
    return AccountInfo(
      name: f.text('name'),
      rights: f.texts('rights'),
      may: f.texts('may'),
      groups: f.texts('groups'),
      kind: f.text('kind', 'password'),
      by: f.text('by'),
      seconds: f.map['seconds'] == null ? null : f.integer('seconds'),
    );
  }

  final String name;
  final List<String> rights;

  /// What the rights allow, each in words.
  final List<String> may;
  final List<String> groups;
  final String kind;
  final String by;
  final int? seconds;

  /// Whether this is a sign-in, which the node can end and which lapses; a key is neither.
  bool get signedIn => by != 'key';
}

/// One sign-in of the asking account, as `GET /api/v1/account/sessions` lists it: the device it was made on, where
/// from, when it was made and last used, and when it ends if it is not used again.
class AccountSignIn {
  const AccountSignIn({
    required this.id,
    required this.device,
    required this.made,
    required this.used,
    this.madeFrom,
    this.usedFrom,
    this.by = 'password',
    this.ends,
    this.current = false,
  });

  factory AccountSignIn.of(Object? value) {
    final f = Fields.of(value);
    DateTime at(int seconds) => DateTime.fromMillisecondsSinceEpoch(seconds * 1000, isUtc: true);
    final ends = f.maybeInteger('ends_unix');
    return AccountSignIn(
      id: f.text('id'),
      device: f.text('device'),
      madeFrom: f.maybeText('made_from'),
      usedFrom: f.maybeText('used_from'),
      made: at(f.integer('made_unix')),
      used: at(f.integer('used_unix')),
      by: f.text('by', 'password'),
      ends: ends == null ? null : at(ends),
      current: f.flag('current'),
    );
  }

  /// What ends it (`DELETE /api/v1/account/sessions/{id}`).
  final String id;

  /// What the device said it is, such as a browser on a system: the device's own words, shown as plain text.
  final String device;
  final String? madeFrom;
  final String? usedFrom;
  final DateTime made;
  final DateTime used;

  /// How it was signed in: `password` or `certificate`.
  final String by;

  /// When it ends if it is not used again; none when it does not.
  final DateTime? ends;

  /// Whether it is the sign-in this client holds.
  final bool current;
}

/// A `pages` session's unit rendered: [width] by [height] pixels of [format] (`bgrx`: blue, green, red and a byte
/// unused), in rows from the top.
class PagePixels {
  const PagePixels({
    required this.unit,
    required this.width,
    required this.height,
    required this.pixels,
    this.format = 'bgrx',
  });

  factory PagePixels.of(Object? value) {
    final f = Fields.of(value);
    final pixels = f.map['pixels'];
    return PagePixels(
      unit: f.integer('unit'),
      width: f.integer('width'),
      height: f.integer('height'),
      format: f.text('format'),
      pixels: pixels is Uint8List ? pixels : Uint8List(0),
    );
  }

  final int unit;
  final int width;
  final int height;
  final String format;
  final Uint8List pixels;
}

/// [item] as the player should open it at [chapter]: its person's place moved to the chapter's start, a time or a
/// unit; as it is when the chapter is neither.
Item atChapter(Item item, Chapter chapter) {
  final state = item.state ?? const UserState();
  final start = chapter.selector.start;
  if (start != null) return item.listed(state: state.at(positionMs: start.inMilliseconds));
  final unit = chapter.selector.firstUnit;
  if (unit != null) return item.listed(state: state.at(unit: unit));
  return item;
}

/// What an item's file is made of, as its page answers it (`media`): the file, a line per picture, sound and subtitle
/// track, pages or a picture's size, and the short badges shown under the title. The node names every codec.
class MediaInfo {
  const MediaInfo({
    this.file,
    this.video = const [],
    this.audio = const [],
    this.subtitles = const [],
    this.pages,
    this.width,
    this.height,
    this.badges = const [],
  });

  factory MediaInfo.of(Object? value) {
    final f = Fields.of(value);
    final file = f.maybe('file');
    return MediaInfo(
      file: file == null ? null : MediaFile.of(file.map),
      video: f.list('video', (v) => MediaTrack.of(v, kind: MediaTrack.picture)),
      audio: f.list('audio', (v) => MediaTrack.of(v, kind: MediaTrack.sound)),
      subtitles: f.list('subtitles', (v) => MediaTrack.of(v, kind: MediaTrack.subtitle)),
      pages: f.maybeInteger('pages'),
      width: f.maybeInteger('width'),
      height: f.maybeInteger('height'),
      badges: f.texts('badges'),
    );
  }

  final MediaFile? file;
  final List<MediaTrack> video;
  final List<MediaTrack> audio;
  final List<MediaTrack> subtitles;
  final int? pages;
  final int? width;
  final int? height;
  final List<String> badges;

  bool get isEmpty =>
      file == null && video.isEmpty && audio.isEmpty && subtitles.isEmpty && pages == null && width == null;
}

/// The file an item's bytes are; [folder] only for one who may edit or manage.
class MediaFile {
  const MediaFile({
    this.library,
    this.name = '',
    this.folder,
    this.format,
    this.formatName,
    this.size,
    this.modified,
    this.bitRate,
  });

  factory MediaFile.of(Object? value) {
    final f = Fields.of(value);
    final modified = f.map['modified'];
    return MediaFile(
      library: f.maybeText('library'),
      name: f.text('name'),
      folder: f.maybeText('folder'),
      format: f.maybeText('format'),
      formatName: f.maybeText('format_name'),
      size: f.maybeInteger('size'),
      modified: modified == null ? null : '$modified',
      bitRate: f.maybeInteger('bit_rate'),
    );
  }

  final String? library;
  final String name;
  final String? folder;
  final String? format;
  final String? formatName;
  final int? size;
  final String? modified;
  final int? bitRate;
}

/// One track of an item's file: a picture's, a sound's or a subtitle's, each with what the node knows of it.
class MediaTrack {
  const MediaTrack({
    required this.kind,
    this.codec,
    this.codecName,
    this.language,
    this.name,
    this.isDefault = false,
    this.width,
    this.height,
    this.resolution,
    this.profile,
    this.level,
    this.frameRate,
    this.bitDepth,
    this.interlaced,
    this.hdr,
    this.bitRate,
    this.channels,
    this.layout,
    this.sampleRate,
    this.forced = false,
    this.external = false,
  });

  factory MediaTrack.of(Object? value, {required String kind}) {
    final f = Fields.of(value);
    final rate = f.map['frame_rate'];
    final interlaced = f.map['interlaced'];
    return MediaTrack(
      kind: kind,
      codec: f.maybeText('codec'),
      codecName: f.maybeText('codec_name'),
      language: f.maybeText('language'),
      name: f.maybeText('name'),
      isDefault: f.flag('default'),
      width: f.maybeInteger('width'),
      height: f.maybeInteger('height'),
      resolution: f.maybeText('resolution'),
      profile: f.maybeText('profile'),
      level: f.maybeText('level'),
      frameRate: rate is num ? rate.toDouble() : null,
      bitDepth: f.maybeInteger('bit_depth'),
      interlaced: interlaced is bool ? interlaced : null,
      hdr: f.maybeText('hdr'),
      bitRate: f.maybeInteger('bit_rate'),
      channels: f.maybeInteger('channels'),
      layout: f.maybeText('layout'),
      sampleRate: f.maybeInteger('sample_rate'),
      forced: f.flag('forced'),
      external: f.flag('external'),
    );
  }

  /// The three kinds of line, as the node's answer groups them.
  static const picture = 'picture', sound = 'sound', subtitle = 'subtitle';

  final String kind;
  final String? codec;
  final String? codecName;
  final String? language;
  final String? name;
  final bool isDefault;
  final int? width;
  final int? height;
  final String? resolution;
  final String? profile;
  final String? level;
  final double? frameRate;
  final int? bitDepth;
  final bool? interlaced;
  final String? hdr;
  final int? bitRate;
  final int? channels;
  final String? layout;
  final int? sampleRate;
  final bool forced;
  final bool external;
}
