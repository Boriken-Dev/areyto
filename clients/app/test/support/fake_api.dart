import 'dart:async';
import 'dart:typed_data';

import 'package:areyto_app/api/api.dart';
import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/player/control.dart';
import 'package:areyto_app/targets/platform_viewers.dart';
import 'package:caney_access/caney_access.dart' show SignInCall, SignInRequest;
import 'package:flutter/widgets.dart';

Shape still() => const Shape(temporality: 'static', structure: 'single');

Item fakeItem(
  String ref,
  String kind, {
  String type = 'kit',
  String? title,
  Shape? shape,
  String? symbol,
  String? format,
  List<String> art = const [],
  UserState? state,
}) => Item(
  ref: ref,
  id: 'lib:src:$ref',
  contentType: type,
  itemKind: kind,
  shape: shape ?? still(),
  title: title ?? ref,
  format: format,
  icon: IconRef(symbol: symbol),
  art: art,
  state: state,
);

/// Three item kinds, one per card shape, each with its own list columns.
const Catalog fakeCatalog = Catalog([
  ContentTypeInfo(
    id: 'kit',
    title: 'Kit',
    itemKinds: [
      ItemKindInfo(id: 'tall', title: 'Tall', card: 'poster', listColumns: ['year', 'maker']),
      ItemKindInfo(id: 'even', title: 'Even', card: 'square', listColumns: ['size']),
      ItemKindInfo(id: 'broad', title: 'Broad', card: 'wide', listColumns: ['year', 'length']),
    ],
    facets: [
      FacetDef(id: 'year', title: 'Year'),
      FacetDef(id: 'maker', title: 'Maker'),
      FacetDef(id: 'size', title: 'Size'),
      FacetDef(id: 'length', title: 'Length'),
      FacetDef(id: 'layer', title: 'Layer', hierarchical: true),
    ],
  ),
]);

/// An [AreytoApi] answering from memory, recording what it was asked.
class FakeApi implements AreytoApi {
  FakeApi({
    List<Item>? items,
    this.views = const ['list', 'card', 'map', 'timeline', 'graph'],
    this.counts = const [],
    this.values = const {},
    this.mapAnswer = const MapAnswer(zoom: 2),
    this.timelineAnswer = const Timeline(unit: 'year'),
    this.graphAnswer = const Graph(),
    this.offers = const [],
    this.catalogAnswer = fakeCatalog,
    this.describesTypes = true,
    this.tiles = const [],
  }) : itemList = [
         ...(items ?? [fakeItem('a', 'tall'), fakeItem('b', 'even'), fakeItem('c', 'broad')]),
       ];

  final List<Item> itemList;
  final List<String> views;
  final List<FacetCount> counts;
  final Map<String, List<FacetValue>> values;
  final MapAnswer mapAnswer;

  /// The tile sets the node serves.
  final List<TileSet> tiles;
  final Timeline timelineAnswer;
  final Graph graphAnswer;
  final List<Offer> offers;
  final Catalog catalogAnswer;

  /// Whether the node answers its content types; one that does not refuses with 404.
  final bool describesTypes;
  final List<String> asked = [];

  @override
  Map<String, String> get headers => const {'Authorization': 'Bearer test'};

  @override
  Future<(int, Object?)> signIn(SignInRequest request, {required Future<void> givenUp, bool cookie = false}) async =>
      request.call == SignInCall.offer
      ? (
          200,
          {
            'kind': 'more',
            'methods': ['password'],
            'next': false,
            'certificate': false,
          },
        )
      : (401, {'kind': 'refused', 'reason': 'failed', 'ended': false});

  /// The person's state of each item, by ref, listed with it as the node's page does.
  final Map<String, UserState> states = {};

  /// Every items page asked, as (query, offset).
  final List<(String, int)> pages = [];

  /// Holds back the answer to a call until what it answers completes; a call is named `items QUERY@OFFSET`,
  /// `item REF`, `matches REF`, `parts REF`, `playback REF`, `timeline UNIT QUERY`, `graph QUERY`, `state REF`,
  /// `put-state REF` and `place REF` (before the node keeps it), `put-answer REF` and `place-answer REF` (after).
  Future<void>? Function(String call)? answerAfter;

  /// The refusal a call gets, when it gives one.
  ApiRefusal? Function(String call)? refuse;

  /// The calls whose askers gave up on them.
  final List<String> cancelled = [];

  /// The items and facet counts of each query, where they differ.
  List<Item>? Function(String query)? itemsOf;
  List<FacetCount>? Function(String query)? countsOf;

  Future<void> _answer(String call) async {
    await answerAfter?.call(call);
    if (refuse?.call(call) case final ApiRefusal refusal) throw refusal;
  }

  @override
  Future<ItemsPage> items({
    String query = '',
    int offset = 0,
    int limit = 100,
    String sort = '',
    bool counts = false,
    Future<void>? cancel,
  }) async {
    asked.add(sort.isEmpty ? 'items $query' : 'items $query sort:$sort');
    pages.add((query, offset));
    final call = 'items $query@$offset';
    unawaited(cancel?.then((_) => cancelled.add(call)));
    await _answer(call);
    // As the node does: `state:going` is what the person began and did not finish, `played` the latest first.
    var list = itemsOf?.call(query) ?? itemList;
    if (query.split(' ').contains('state:going')) {
      list = [
        for (final i in itemList)
          if ((states[i.ref]?.positionMs ?? 0) > 0 || (states[i.ref]?.unit ?? 0) > 0) i,
      ];
    }
    if (sort == 'played') {
      list = [...list]..sort((a, b) => (states[b.ref]?.lastPlayed ?? '').compareTo(states[a.ref]?.lastPlayed ?? ''));
    }
    // As the node does: at most 100 a page.
    final end = (offset + limit.clamp(0, 100)).clamp(0, list.length);
    return ItemsPage(
      total: list.length,
      items: [
        for (final i in list.sublist(offset.clamp(0, end), end)) i.listed(values: values[i.ref], state: states[i.ref]),
      ],
      // As the node does: only when asked.
      counts: counts ? countsOf?.call(query) ?? this.counts : const [],
      views: views,
    );
  }

  /// The people and notices each item's page carries, by ref.
  final Map<String, List<Credit>> peopleLists = {};
  final Map<String, List<String>> noticeLists = {};

  /// What each item's file is made of, by ref, as the node answers it.
  final Map<String, Object?> mediaAnswers = {};

  /// Refs the node answers 404 for: gone, or out of the person's view.
  final Set<String> gone = {};

  @override
  Future<ItemDetail> item(String ref) async {
    asked.add('item $ref');
    final answered = itemList.where((i) => i.ref == ref).firstOrNull;
    await _answer('item $ref');
    if (gone.contains(ref)) throw ApiRefusal(404, 'item $ref', code: 'not_found');
    return ItemDetail(
      // As it stood when it was asked: an answer held back is an old one.
      item: answered ?? fakeItem(ref, 'even'),
      values: values[ref] ?? const [],
      parts: [for (final p in partLists[ref] ?? const <Item>[]) p.ref],
      chapters: chapterLists[ref] ?? const [],
      people: peopleLists[ref] ?? const [],
      notices: noticeLists[ref] ?? const [],
      media: MediaInfo.of(mediaAnswers[ref]),
    );
  }

  /// What each item's lookups found, by ref; a choice is recorded in [asked] and, when refused, throws this status.
  final Map<String, ItemMatches> matchAnswers = {};
  int? refuseChoice;

  @override
  Future<ItemMatches> matches(String ref) async {
    asked.add('matches $ref');
    final answered = matchAnswers[ref] ?? const ItemMatches();
    await _answer('matches $ref');
    return answered;
  }

  @override
  Future<void> chooseMatch(
    String ref, {
    required String provider,
    String? key,
    bool none = false,
    bool again = false,
  }) async {
    asked.add(
      'choose $ref $provider ${key ?? (none
              ? 'none'
              : again
              ? 'again'
              : '')}',
    );
    if (refuseChoice case final int status) throw ApiRefusal(status, 'refused');
  }

  @override
  String candidatePictureUrl(String ref, String provider, int index, {int edge = 256}) =>
      'http://node.invalid/api/v1/items/$ref/matches/$provider/candidates/$index/picture?edge=$edge';

  @override
  Future<Catalog> catalog() async {
    asked.add('types');
    return describesTypes ? catalogAnswer : throw const ApiRefusal(404, 'no route', code: 'not_found');
  }

  @override
  Future<List<LibraryInfo>> libraries({Future<void>? cancel}) async {
    asked.add('libraries');
    return const [
      LibraryInfo(id: 'one', name: 'One', contentTypes: ['kit']),
    ];
  }

  @override
  Future<MapAnswer> map({String query = '', required int zoom, String? box}) async {
    asked.add('map $zoom');
    return mapAnswer;
  }

  @override
  Future<List<TileSet>> tileSets() async => tiles;

  @override
  String tileTemplate(String set) => 'http://node.invalid/api/v1/tiles/$set/{z}/{x}/{y}';

  @override
  Future<Timeline> timeline({String query = '', String unit = 'year'}) async {
    asked.add('timeline $unit $query');
    await _answer('timeline $unit $query');
    return timelineOf?.call(query) ?? timelineAnswer;
  }

  Timeline? Function(String query)? timelineOf;
  Graph? Function(String query)? graphOf;

  @override
  Future<Graph> graph({String query = ''}) async {
    asked.add('graph $query');
    await _answer('graph $query');
    return graphOf?.call(query) ?? graphAnswer;
  }

  @override
  Future<List<Offer>> targets(String ref) async => offers;

  /// What each item comes with besides its playback choices, by ref; a node that cannot say throws what is here.
  final Map<String, List<OutputOffer>> outputLists = {};
  Exception? refuseOutputs;

  @override
  Future<List<OutputOffer>> outputs(String ref, {Future<void>? cancel}) async {
    asked.add('outputs $ref');
    if (refuseOutputs case final Exception refusal) throw refusal;
    return outputLists[ref] ?? const [];
  }

  /// Answers a [read]; without it nothing is there.
  Future<Uint8List> Function(String path, Future<void>? cancel)? reader;

  @override
  Future<Uint8List> read(String path, {required String accept, Future<void>? cancel}) {
    asked.add('read $path');
    return reader?.call(path, cancel) ?? Future.error(ApiRefusal(404, 'no route for $path', code: 'not_found'));
  }

  /// The parts each item has, by ref.
  final Map<String, List<Item>> partLists = {};

  @override
  Future<List<Item>> parts(String ref, {String query = ''}) async {
    asked.add(query.isEmpty ? 'parts $ref' : 'parts $ref $query');
    final answered = partLists[ref] ?? const <Item>[];
    await _answer('parts $ref');
    return answered;
  }

  /// Every visibility set, in order; a set is refused with this status when it is set.
  final List<(String, String)> visibilities = [];
  int? refuseVisibility;

  @override
  Future<Item> setVisibility(String ref, String visibility) async {
    asked.add('visibility $ref $visibility');
    if (refuseVisibility case final int status) throw ApiRefusal(status, 'refused');
    visibilities.add((ref, visibility));
    final i = itemList.indexWhere((i) => i.ref == ref);
    final was = i < 0 ? fakeItem(ref, 'even') : itemList[i];
    final now = Item(
      ref: was.ref,
      id: was.id,
      contentType: was.contentType,
      itemKind: was.itemKind,
      shape: was.shape,
      title: was.title,
      icon: was.icon,
      art: was.art,
      visibility: visibility,
      outOfView: visibility == 'shown' ? null : visibility,
    );
    if (i >= 0) itemList[i] = now;
    return now;
  }

  /// The chapters each item's page carries, by ref.
  final Map<String, List<Chapter>> chapterLists = {};

  /// Refuses making an entry with this status when set.
  int? refuseParts;

  @override
  Future<Item> makePart(String ref, {required String title, required int first, required int last}) async {
    asked.add('make-part $ref $title $first $last');
    if (refuseParts case final int status) throw ApiRefusal(status, 'refused');
    final made = fakeItem('$ref-$first-$last', 'broad', title: title);
    partLists[ref] = [...?partLists[ref], made];
    return made;
  }

  @override
  String artworkUrl(String ref, String role, {int edge = 512}) =>
      'http://node.invalid/api/v1/items/$ref/artwork/$role?edge=$edge';

  @override
  String contentUrl(String ref, {int? maxEdge}) =>
      'http://node.invalid/api/v1/items/$ref/content${maxEdge == null ? '' : '?limit.max_edge=$maxEdge'}';

  @override
  Future<String> play(String ref, {required String target, String destination = ''}) async {
    asked.add('play $ref $target');
    return 's1';
  }

  /// How each item can be played, by ref; one not here plays as it is.
  final Map<String, Playback> playbacks = {};

  /// What each playback was asked with, in order.
  final List<PlaybackAsk> playbackAsks = [];

  @override
  Future<Playback> playback(String ref, PlaybackAsk ask) async {
    asked.add('playback $ref');
    playbackAsks.add(ask);
    await _answer('playback $ref');
    return playbacks[ref] ??
        Playback(
          choices: [
            PlaybackChoice(
              how: 'original',
              format: itemList.where((i) => i.ref == ref).firstOrNull?.format ?? '',
              url: 'http://node.invalid/api/v1/items/$ref/stream',
              takes: true,
            ),
          ],
        );
  }

  @override
  Future<Ticket> ticket(String ref) async {
    await _answer('ticket $ref');
    return Ticket(ticket: 't', url: 'http://node.invalid/api/v1/items/$ref/stream');
  }

  /// Every state written, in order.
  final List<(String, UserState)> written = [];

  /// Every write of a place alone, in order, as (ref, position, unit, finished).
  final List<(String, int?, int?, bool)> places = [];

  /// The node's clock, which dates a place.
  String now = '2026-12-22T09:30:05Z';

  /// Whether the node has the route for a place alone; an older one refuses it with 404.
  bool hasPlaceRoute = true;

  @override
  Future<UserState> state(String ref) async {
    asked.add('read-state $ref');
    final answered = states[ref] ?? const UserState();
    await _answer('state $ref');
    return answered;
  }

  @override
  Future<UserState> putState(String ref, UserState state) async {
    asked.add('state $ref');
    await _answer('put-state $ref');
    written.add((ref, state));
    states[ref] = state;
    await _answer('put-answer $ref');
    return state;
  }

  @override
  Future<UserState> putPlace(String ref, {int? positionMs, int? unit, bool finished = false}) async {
    asked.add('place $ref');
    if (!hasPlaceRoute) throw const ApiRefusal(404, 'no route', code: 'not_found');
    await _answer('place $ref');
    places.add((ref, positionMs, unit, finished));
    final was = states[ref] ?? const UserState();
    final state = UserState(
      positionMs: positionMs,
      unit: unit,
      played: was.played + (finished ? 1 : 0),
      lastPlayed: now,
      favourite: was.favourite,
      rating: was.rating,
      hidden: was.hidden,
    );
    written.add((ref, state));
    states[ref] = state;
    // The answer may be lost after the node kept the write.
    await _answer('place-answer $ref');
    return state;
  }

  @override
  Future<UserState> setHidden(String ref, bool hidden) async {
    asked.add('hidden $ref $hidden');
    final was = states[ref] ?? const UserState();
    final state = UserState(
      positionMs: was.positionMs,
      unit: was.unit,
      played: was.played,
      lastPlayed: was.lastPlayed,
      favourite: was.favourite,
      rating: was.rating,
      hidden: hidden,
    );
    written.add((ref, state));
    states[ref] = state;
    return state;
  }

  /// The rows every session of the fake's gives; a test adds to it as a live item's clock would.
  final List<Map<String, Object?>> rowTable = [];

  @override
  Future<List<Map<String, Object?>>> rows(String session, {int offset = 0, int count = 100}) async {
    asked.add('rows $session $offset $count');
    final end = (offset + count.clamp(0, 100)).clamp(0, rowTable.length);
    return offset >= end ? const [] : rowTable.sublist(offset, end);
  }

  /// A unit's pixels: every pixel blue `unit * 10`, green 20, red 30, as `bgrx`.
  @override
  Future<PagePixels> page(String session, int unit, {required int width, required int height}) async {
    asked.add('page $session $unit $width $height');
    final pixels = Uint8List(width * height * 4);
    for (var i = 0; i < pixels.length; i += 4) {
      pixels
        ..[i] = unit * 10
        ..[i + 1] = 20
        ..[i + 2] = 30;
    }
    return PagePixels(unit: unit, width: width, height: height, pixels: pixels);
  }

  @override
  Future<void> stop(String session) async => asked.add('stop $session');

  /// Who the node takes the client for; nobody (a 401) when unset.
  AccountInfo? accountAnswer = const AccountInfo(name: 'ana', seconds: 3600);

  @override
  Future<AccountInfo> account() async {
    asked.add('account');
    return accountAnswer ?? (throw const ApiRefusal(401, 'unauthorized', code: 'unauthorized'));
  }

  @override
  Future<void> signOut({bool everywhere = false, Future<void>? cancel}) async =>
      asked.add(everywhere ? 'sign-out everywhere' : 'sign-out');

  /// The account's sign-ins, as the node lists them; ending one takes it out.
  final List<AccountSignIn> signInList = [];

  @override
  Future<List<AccountSignIn>> signIns() async {
    asked.add('sign-ins');
    return [...signInList];
  }

  @override
  Future<void> endSignIn(String id) async {
    asked.add('end-sign-in $id');
    if (!signInList.any((s) => s.id == id)) throw ApiRefusal(404, 'sign-in $id', code: 'not_found');
    signInList.removeWhere((s) => s.id == id);
  }

  @override
  Future<void> signOutOthers() async {
    asked.add('sign-out others');
    signInList.removeWhere((s) => !s.current);
  }
}

/// A platform with a player for everything, which draws nothing.
class PlayingViewers implements PlatformViewers {
  const PlayingViewers();

  @override
  bool plays(String? format) => true;

  @override
  bool hosts(String? format) => true;

  @override
  List<String> get takes => const [];

  @override
  int? get linkKbps => null;

  @override
  Widget player(
    String url, {
    String? format,
    Duration? start,
    PositionCallback? onPosition,
    MediaControl? control,
    ValueChanged<String>? onFailed,
    List<PlaySize> sizes = const [],
  }) => const SizedBox(key: ValueKey('fake-player'));
}
