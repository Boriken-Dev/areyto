import 'dart:async';

import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';

import 'api/models.dart';
import 'routes.dart';

/// One page of the stack: its route, and what the app holds of it in memory alone (the item already read, the items it
/// was opened among, its chapters), which no address carries.
class PageEntry {
  PageEntry(this.route, {this.item, this.among = const [], this.chapters = const [], this.pushed = false})
    : key = UniqueKey();

  /// Its address; a change of what it shows (a list's filters, the search's text) changes it in place.
  AppRoute route;
  Item? item;
  final List<Item> among;
  final List<Chapter> chapters;

  /// Whether the page under this one has a history entry of its own just before this one's, so going back in the app
  /// goes back in the browser too. A page reached by a link or a reload has none.
  final bool pushed;

  final LocalKey key;

  final Completer<void> _closed = Completer();

  /// Completes when the page leaves the stack.
  Future<void> get closed => _closed.future;
}

/// The app's pages over the browser's history: what the address names, and the pages under it. A section is the
/// foot of the stack; an item, its player and the search go over it.
///
/// A navigation in the app adds a history entry; a change of what a list shows replaces the entry ([replaceSection]);
/// back, forward and an address typed arrive as [setNewRoutePath]. Going back in the app over a page that has a
/// history entry under it goes back in the browser ([historyBack]), so the browser's forward still leads to it.
class AppRouterDelegate extends RouterDelegate<AppRoute>
    with ChangeNotifier, PopNavigatorRouterDelegateMixin<AppRoute> {
  AppRouterDelegate({required this.builder, this.historyBack});

  /// Draws the app over the delegate: the sign-in, or the pages of [stack].
  final Widget Function(BuildContext context, AppRouterDelegate pages) builder;

  /// Goes one entry back in the browser's history; none off the web.
  final VoidCallback? historyBack;

  @override
  final GlobalKey<NavigatorState> navigatorKey = GlobalKey();

  List<PageEntry> _stack = [PageEntry(const SectionRoute(SectionRoute.home))];

  /// Puts [stack] in place, closing each page that left.
  void _set(List<PageEntry> stack) {
    for (final e in _stack) {
      if (!stack.contains(e) && !e._closed.isCompleted) e._closed.complete();
    }
    _stack = stack;
  }

  /// Whether an entry was taken off for a back in the browser that has not come yet.
  bool _goingBack = false;

  /// The pages, the section first.
  List<PageEntry> get stack => List.unmodifiable(_stack);

  /// The section at the foot of the stack.
  SectionRoute get section => _stack.first.route as SectionRoute;

  /// The page shown.
  PageEntry get top => _stack.last;

  @override
  AppRoute get currentConfiguration => _stack.last.route;

  @override
  Widget build(BuildContext context) => builder(context, this);

  @override
  Future<void> setInitialRoutePath(AppRoute configuration) {
    _set(switch (configuration) {
      final SectionRoute s => [PageEntry(s)],
      ItemRoute(play: true, :final ref) => [
        PageEntry(const SectionRoute(SectionRoute.home)),
        PageEntry(ItemRoute(ref)),
        PageEntry(configuration),
      ],
      _ => [PageEntry(const SectionRoute(SectionRoute.home)), PageEntry(configuration)],
    });
    notifyListeners();
    return SynchronousFuture(null);
  }

  @override
  Future<void> setNewRoutePath(AppRoute configuration) {
    if (_goingBack && configuration == _stack.last.route) {
      _goingBack = false;
      notifyListeners();
      return SynchronousFuture(null);
    }
    _goingBack = false;
    final at = _stack.lastIndexWhere((e) => e.route == configuration);
    if (at >= 0) {
      _set(_stack.sublist(0, at + 1));
    } else if (configuration is SectionRoute) {
      _set([PageEntry(configuration)]);
    } else {
      _set([..._stack, PageEntry(configuration, pushed: true)]);
    }
    notifyListeners();
    return SynchronousFuture(null);
  }

  /// Opens [route] over the page shown, with a history entry of its own; [item], [among] and [chapters] are what the
  /// app already holds of it. Answers when the page leaves the stack.
  Future<void> push(AppRoute route, {Item? item, List<Item> among = const [], List<Chapter> chapters = const []}) {
    final entry = PageEntry(route, item: item, among: among, chapters: chapters, pushed: true);
    _set([..._stack, entry]);
    notifyListeners();
    return entry.closed;
  }

  /// Shows [section] in place of every page, with a history entry of its own.
  void showSection(SectionRoute section) {
    if (_stack.length == 1 && section == this.section) return;
    _set([PageEntry(section)]);
    notifyListeners();
  }

  /// Drops what the pages hold in memory (the items read, with one person's place in them), keeping their addresses.
  void forget() {
    _set([for (final e in _stack) PageEntry(e.route, pushed: e.pushed)]);
    notifyListeners();
  }

  /// What the section shows changed (a filter, the order, the view): its address follows in the entry shown, adding
  /// none, so typing or ticking makes no history of its own.
  void replaceSection(SectionRoute section) {
    if (section == this.section) return;
    _stack.first.route = section;
    _neglected();
  }

  /// The search's text changed: its address follows in the entry shown.
  void replaceTop(AppRoute route) {
    if (route == top.route) return;
    top.route = route;
    _neglected();
  }

  /// Tells the router of a change that replaces the history entry shown.
  void _neglected() {
    final context = navigatorKey.currentContext;
    if (context == null) {
      notifyListeners();
    } else {
      Router.neglect(context, notifyListeners);
    }
  }

  /// Something drawn in the stack changed (an item read, its title known), with no change of address.
  void refresh() => notifyListeners();

  /// The navigator took [key]'s page off: a back in the app. Over a page with a history entry of its own, the
  /// browser goes back as well; otherwise the entry shown names the page now under it.
  void removed(LocalKey key) {
    final at = _stack.indexWhere((e) => e.key == key);
    if (at <= 0) return;
    final gone = _stack[at];
    _set(_stack.sublist(0, at));
    final back = historyBack;
    if (gone.pushed && back != null) {
      _goingBack = true;
      back();
      return;
    }
    _neglected();
  }
}

/// Reads an address as an [AppRoute] and writes one back; the router's state is not used.
class AppRouteParser extends RouteInformationParser<AppRoute> {
  const AppRouteParser();

  @override
  Future<AppRoute> parseRouteInformation(RouteInformation routeInformation) =>
      SynchronousFuture(AppRoute.parse(routeInformation.uri));

  @override
  RouteInformation restoreRouteInformation(AppRoute configuration) => RouteInformation(uri: configuration.address);
}
