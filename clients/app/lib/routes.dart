import 'package:flutter/foundation.dart';

/// What a library, or everything, shows: its view, the facet terms picked, the order, whether what is out of view is
/// listed too, and text added to its query. Each is in the page's address, so a link or a reload shows the same list.
@immutable
class ListState {
  const ListState({
    this.view,
    this.picked = const [],
    this.sort,
    this.descending = false,
    this.hidden = false,
    this.text = '',
  });

  /// The view chosen (`card`, `list`, ...); the one kept for the section when none.
  final String? view;

  /// The facet terms picked, in the order they were.
  final List<String> picked;

  /// `''` for the title, a facet id, or none for the node's order.
  final String? sort;
  final bool descending;

  /// Whether what is out of view is listed too.
  final bool hidden;

  /// Text added to the section's query.
  final String text;

  static const ListState none = ListState();

  ListState copyWith({
    String? view,
    List<String>? picked,
    String? Function()? sort,
    bool? descending,
    bool? hidden,
    String? text,
  }) => ListState(
    view: view ?? this.view,
    picked: picked ?? this.picked,
    sort: sort == null ? this.sort : sort(),
    descending: descending ?? this.descending,
    hidden: hidden ?? this.hidden,
    text: text ?? this.text,
  );

  /// The address's query: `view`, one `f` per term, `sort` (`title`, a facet, `-` before it for the reverse), `hidden`
  /// and `q`.
  Map<String, List<String>> get query => {
    'view': ?(view == null ? null : [view!]),
    if (picked.isNotEmpty) 'f': picked,
    if (sort != null) 'sort': ['${descending ? '-' : ''}${sort!.isEmpty ? 'title' : 'facet.$sort'}'],
    if (hidden) 'hidden': const ['1'],
    if (text.isNotEmpty) 'q': [text],
  };

  static ListState of(Map<String, List<String>> query) {
    String? one(String key) => query[key]?.firstOrNull;
    var sort = one('sort');
    final descending = sort?.startsWith('-') ?? false;
    if (descending) sort = sort!.substring(1);
    return ListState(
      view: one('view'),
      picked: [...?query['f']],
      sort: switch (sort) {
        null => null,
        'title' => '',
        final s when s.startsWith('facet.') && s.length > 6 => s.substring(6),
        _ => null,
      },
      descending: descending && sort != null,
      hidden: one('hidden') == '1',
      text: one('q') ?? '',
    );
  }

  @override
  bool operator ==(Object other) =>
      other is ListState &&
      other.view == view &&
      listEquals(other.picked, picked) &&
      other.sort == sort &&
      other.descending == descending &&
      other.hidden == hidden &&
      other.text == text;

  @override
  int get hashCode => Object.hash(view, Object.hashAll(picked), sort, descending, hidden, text);
}

/// A page of the app, as its address names it. The address is a path under wherever the node mounts the app, and holds
/// no credential.
@immutable
sealed class AppRoute {
  const AppRoute();

  /// The route an address names; [UnknownRoute] for one the app has no page for.
  factory AppRoute.parse(Uri address) {
    final segments = address.pathSegments.where((s) => s.isNotEmpty).toList();
    final query = address.queryParametersAll;
    return switch (segments) {
      [] => SectionRoute(SectionRoute.home, list: ListState.of(query)),
      ['all'] => SectionRoute(SectionRoute.everything, list: ListState.of(query)),
      ['library', final id] => SectionRoute(SectionRoute.libraryId(id), list: ListState.of(query)),
      ['item', final ref] => ItemRoute(ref),
      ['item', final ref, 'play'] => ItemRoute(ref, play: true),
      ['search'] => SearchRoute(query['q']?.firstOrNull ?? ''),
      ['settings'] => const SettingsRoute(),
      ['settings', final section] when SettingsRoute.sections.contains(section) => SettingsRoute(section),
      ['settings', final section, final id] when SettingsRoute.listed.contains(section) => SettingsRoute(section, id),
      _ => UnknownRoute(address),
    };
  }

  /// The address, relative to where the app is mounted.
  Uri get address;

  /// The pages under this one where its address was all there was to open it by, the first first; none under a
  /// section.
  List<AppRoute> get under => switch (this) {
    SectionRoute() => const [],
    ItemRoute(play: true, :final ref) => [const SectionRoute(SectionRoute.home), ItemRoute(ref)],
    _ => const [SectionRoute(SectionRoute.home)],
  };
}

/// A section of the shell: the home, everything, or one library.
final class SectionRoute extends AppRoute {
  const SectionRoute(this.section, {this.list = ListState.none});

  static const String home = 'home';
  static const String everything = 'all';

  /// The id of a library's section.
  static String libraryId(String library) => 'library:$library';

  /// The section's id, as the shell names it.
  final String section;
  final ListState list;

  SectionRoute withList(ListState list) => SectionRoute(section, list: list);

  @override
  Uri get address {
    final path = switch (section) {
      home => <String>[],
      everything => ['all'],
      final s when s.startsWith('library:') => ['library', s.substring('library:'.length)],
      final s => ['library', s],
    };
    final query = list.query.isEmpty ? null : list.query;
    // The home is `/`, which no list of segments writes.
    return path.isEmpty
        ? Uri(path: '/', queryParameters: query)
        : Uri(pathSegments: ['', ...path], queryParameters: query);
  }

  @override
  bool operator ==(Object other) => other is SectionRoute && other.section == section && other.list == list;

  @override
  int get hashCode => Object.hash(section, list);
}

/// One item's page, or the item playing.
final class ItemRoute extends AppRoute {
  const ItemRoute(this.ref, {this.play = false});

  /// The item's ref: its id as base64url, which keeps any character of the id through an address.
  final String ref;
  final bool play;

  @override
  Uri get address => Uri(pathSegments: ['', 'item', ref, if (play) 'play']);

  @override
  bool operator ==(Object other) => other is ItemRoute && other.ref == ref && other.play == play;

  @override
  int get hashCode => Object.hash(ref, play);
}

/// The search, with the text typed so far.
final class SearchRoute extends AppRoute {
  const SearchRoute([this.text = '']);

  final String text;

  @override
  Uri get address => Uri(pathSegments: ['', 'search'], queryParameters: text.isEmpty ? null : {'q': text});

  @override
  bool operator ==(Object other) => other is SearchRoute && other.text == text;

  @override
  int get hashCode => text.hashCode;
}

/// Settings: the sections, one of them, or one of what a section lists. The same page draws them all.
final class SettingsRoute extends AppRoute {
  const SettingsRoute([this.section, this.id]);

  static const String you = 'you';
  static const String devices = 'devices';
  static const String playback = 'playback';
  static const String hidden = 'hidden';
  static const String libraries = 'libraries';
  static const String extensions = 'extensions';
  static const String people = 'people';
  static const String server = 'server';

  /// The person's own sections, then the server's, for whoever may manage it.
  static const List<String> own = [you, devices, playback, hidden];
  static const List<String> ofServer = [libraries, extensions, people, server];
  static const List<String> sections = [...own, ...ofServer];

  /// The sections that list what can be opened on its own.
  static const List<String> listed = [libraries, extensions, people];

  final String? section;
  final String? id;

  /// Whether it shows something of the server's, which takes the right to manage it.
  bool get forManagers => ofServer.contains(section);

  @override
  Uri get address => Uri(pathSegments: ['', 'settings', ?section, ?id]);

  @override
  bool operator ==(Object other) => other is SettingsRoute && other.section == section && other.id == id;

  @override
  int get hashCode => Object.hash(SettingsRoute, section, id);
}

/// An address the app has no page for.
final class UnknownRoute extends AppRoute {
  const UnknownRoute(this.asked);

  final Uri asked;

  @override
  Uri get address => asked;

  @override
  bool operator ==(Object other) => other is UnknownRoute && other.asked == asked;

  @override
  int get hashCode => asked.hashCode;
}
