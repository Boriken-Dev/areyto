import 'dart:async';

import 'package:caney/shell.dart' show DeferredPart, PageStack, SelectableTextArea, ShellWordsScope, StackPage;
import 'package:caney/sign_in.dart' show SignInStrings, SignOutFlow;
import 'package:caney/timers.dart' show LongTimer;
import 'package:caney/window_files.dart' show openLink;
import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import 'api/api.dart';
import 'api/models.dart';
import 'deferred.dart';
import 'elsewhere/holder.dart';
import 'layout_store.dart';
import 'node_address.dart';
import 'player/player_page.dart' deferred as player;
import 'routes.dart';
import 'sections/devices.dart';
import 'sections/home.dart';
import 'sections/item.dart';
import 'sections/library.dart';
import 'sections/search.dart';
import 'settings/settings_page.dart' deferred as settings;
import 'shell/scaffold_shell.dart';
import 'sign_in.dart';
import 'strings.dart';
import 'targets/picture.dart';
import 'targets/registry.dart';
import 'theme.dart';
import 'views/link.dart';

final DeferredPart _playerPart = DeferredPart(player.loadLibrary);
final DeferredPart _settingsPart = DeferredPart(settings.loadLibrary);

/// Where the app stands with its node.
enum _Door {
  /// Asking the node whether the browser's sign-in still holds; nothing is drawn meanwhile.
  asking,

  /// The node could not be asked.
  unreachable,

  /// The browser is still signed in until the node has ended the sign-in.
  leaving,

  /// Nobody is signed in: the sign-in screen.
  out,

  /// Signed in: the catalog.
  signedIn,
}

/// The app: sign in to a node, then its catalog by section, every page at an address of its own.
///
/// On the web the browser keeps the sign-in, as the node's cookie: opening the page asks the node who it is first
/// ([resume]), and goes straight to the page asked for when it is someone, to the sign-in screen and then that page
/// when it is nobody. Elsewhere a sign-in is a bearer in memory.
class AreytoApp extends StatefulWidget {
  const AreytoApp({
    super.key,
    this.session,
    this.registry,
    this.makeApi,
    this.resume,
    this.node,
    this.servedByNode,
    this.routes,
    this.follows,
    this.layout,
  });

  /// A node already signed in to; the sign-in screen, or [resume], first when unset.
  final NodeSession? session;
  final TargetRegistry? registry;

  /// How the app makes a client; the node's HTTP API when unset.
  final ApiFactory? makeApi;

  /// How a sign-in the client already holds is found when the app opens: the browser's cookie on the web, none
  /// elsewhere.
  final SessionResume? resume;

  /// The node's address; on the web the page's own base when unset.
  final Uri? node;

  /// Whether the node served the app, as [NodeSignIn.servedByNode].
  final bool? servedByNode;

  /// The page's address and history; the platform's when unset.
  final PlatformRouteInformationProvider? routes;

  /// Whether the address is written; in a browser when unset.
  final bool? follows;

  /// Where layout choices are kept; the browser's storage, or memory, when unset.
  final LayoutStore? layout;

  @override
  State<AreytoApp> createState() => _AreytoAppState();
}

class _AreytoAppState extends State<AreytoApp> {
  NodeSession? _session;
  late Uri? _base = widget.node ?? (kIsWeb ? documentNode() : null);
  bool _startAtAddress = false;
  String? _notice;
  LongTimer? _lapse;

  /// The sign-out of a sign-in the browser holds, until it succeeds. Until then the cookie would sign the same person
  /// in again, so that node is not asked who the browser is.
  _Leaving? _leaving;
  late _Door _door;
  late final LayoutStore _layout = widget.layout ?? LayoutStore.lasting();

  /// The pages of whoever is signed in; their addresses outlast the sign-in.
  late final PageStack<AppRoute> _pages = PageStack(
    foot: const SectionRoute(SectionRoute.home),
    address: (page) => page.address,
    read: AppRoute.parse,
    under: (page) => page.under,
    footInPlace: true,
  );

  /// Where what a move to or from a device came to is said.
  final _messenger = GlobalKey<ScaffoldMessengerState>();

  /// Playing on devices, as the sign-in has it.
  Casting? _casting;

  /// Tells that [_draw] has something else to draw.
  final _changed = ValueNotifier(0);
  late final RouterConfig<RouteInformation> _router = _pages.config(
    home: _draw,
    also: _changed,
    information: widget.routes,
    follows: widget.follows,
  );

  ApiFactory get _makeApi => widget.makeApi ?? httpApi;

  SessionResume? get _resumes => widget.resume ?? (kIsWeb ? resumeByCookie : null);

  @override
  void initState() {
    super.initState();
    final session = widget.session;
    if (session != null) {
      _start(session);
    } else if (_resumes != null && _base != null) {
      _door = _Door.asking;
      _resume();
    } else {
      _door = _Door.out;
    }
  }

  @override
  void dispose() {
    _lapse?.cancel();
    _casting?.dispose();
    _pages.dispose();
    _changed.dispose();
    if (widget.layout == null) _layout.dispose();
    super.dispose();
  }

  void _change(VoidCallback change) {
    change();
    _changed.value++;
  }

  /// Asks the node whether the client is someone already.
  Future<void> _resume() async {
    final base = _base, resume = _resumes;
    if (base == null || resume == null) return;
    if (_door != _Door.asking) _change(() => _door = _Door.asking);
    try {
      final session = await resume(base, _makeApi, _ended);
      if (!mounted) return;
      _change(() => session == null ? _door = _Door.out : _start(session));
    } on ApiRefusal {
      if (mounted) _change(() => _door = _Door.unreachable);
    }
  }

  /// Holds [session], and asks for sign-in again when its sign-in lapses.
  void _start(NodeSession session) {
    _lapse?.cancel();
    _session = session;
    _base = session.base;
    _startAtAddress = false;
    _notice = null;
    _door = _Door.signedIn;
    final lasts = session.lasts;
    _lapse = lasts == null ? null : LongTimer(lasts, _lapsed);
    unawaited(_endCasting(leave: false));
    final casting = _casting = Casting(
      api: session.api,
      // A part that is here is not asked for again, as its view does not.
      load: () async {
        if (!_playerPart.isReady) await _playerPart.load();
      },
      messenger: _messenger,
      onOpen: _openPlayer,
    );
    unawaited(casting.find((casting) => player.castHost(casting)));
  }

  /// Lets the sign-in's playing on devices go, with [leave] ending what it has on one; answers once that is done.
  Future<void> _endCasting({required bool leave}) {
    final casting = _casting;
    _casting = null;
    if (casting == null) return Future.value();
    final left = leave ? casting.leave() : Future<void>.value();
    // After the frame: the pages that listen to it have gone by then.
    unawaited(left.whenComplete(() => WidgetsBinding.instance.endOfFrame).whenComplete(casting.dispose));
    return left;
  }

  /// Shows the player of the item of [ref], in place of another item's.
  void _openPlayer(String ref) {
    final top = _pages.pages.last;
    if (top.page case ItemRoute(play: true, ref: final shown)) {
      if (shown == ref) return;
      _pages.removed(top.key);
    }
    unawaited(_pages.push(ItemRoute(ref, play: true)));
  }

  /// The shortest wait the node's answer sets, so an answer of no time left does not ask again at once.
  static const Duration _soonest = Duration(seconds: 5);

  /// How long a node that could not be asked is left before it is asked again.
  static const Duration _askAgain = Duration(minutes: 1);

  /// The sign-in's time ran out by the app's count: the node says whether it did, since another tab using it keeps it
  /// going. It still answering is more time; only a 401 ends it here.
  Future<void> _lapsed() async {
    final session = _session;
    if (!mounted || session == null) return;
    try {
      _counted(session, await session.api.account());
    } on ApiRefusal catch (e) {
      if (!mounted || !identical(session, _session)) return;
      if (e.unauthorized) return _ended();
      _lapse?.cancel();
      _lapse = LongTimer(_askAgain, _lapsed);
    }
  }

  /// Counts the sign-in's time again from what `/api/v1/account` answered for [session]: its `seconds` left.
  void _counted(NodeSession session, AccountInfo account) {
    if (!mounted || !identical(session, _session)) return;
    _lapse?.cancel();
    final seconds = account.seconds;
    final left = seconds == null ? null : Duration(seconds: seconds);
    _lapse = left == null ? null : LongTimer(left < _soonest ? _soonest : left, _lapsed);
  }

  void _signedIn(NodeSession session) => _change(() => _start(session));

  /// The node no longer takes the sign-in: it lapsed, was ended elsewhere (another tab signed out), or its key was
  /// removed.
  void _ended() {
    if (!mounted || _session == null) return;
    _lapse?.cancel();
    unawaited(_endCasting(leave: false));
    // The page asked for stays, for whoever signs in next; what was read of it as this person does not.
    _pages.forget();
    _change(() {
      _session = null;
      _door = _Door.out;
      _notice = strings.signInLapsed;
    });
  }

  /// How long the node has to end a sign-in before it counts as not ended.
  static const Duration _signOutWait = Duration(seconds: 10);

  void _signOut({bool everywhere = false}) {
    final session = _session;
    _lapse?.cancel();
    // Who signs in next starts at the home, not at this person's page.
    _pages
      ..showFoot(const SectionRoute(SectionRoute.home))
      ..forget();
    // A sign-in is ended on the node for every process, and the browser's cookie taken back; a key is only forgotten
    // here, unless every sign-in of its account is to end.
    final ends = session != null && (everywhere || session.signedIn);
    // What plays on a device is stopped there while the sign-in still stands.
    final left = _endCasting(leave: true);
    final leaving = ends && session.cookie ? _Leaving(session, everywhere, left) : null;
    _change(() {
      _session = null;
      _notice = null;
      if (leaving != null) _leaving = leaving;
      _door = leaving == null ? _Door.out : _Door.leaving;
    });
    // Where the browser holds it, the screen that follows asks the node and stays until it has.
    if (leaving == null && ends) {
      // Its token is forgotten with the session, whatever the node says.
      unawaited(left.whenComplete(() => session.api.signOut(everywhere: everywhere)).catchError((Object _) {}));
    }
  }

  /// Asks the node to end the sign-in the browser holds; it throws when that may still stand. The request is ended at
  /// [givenUp]: a late answer would clear the cookie of whoever signed in since.
  Future<void> _leave(_Leaving leaving, Future<void> givenUp) async {
    if (leaving.elsewhere) _change(() => leaving.elsewhere = false);
    await Future.any([leaving.left, givenUp]);
    try {
      await leaving.session.api.signOut(everywhere: leaving.everywhere, cancel: givenUp);
    } on ApiRefusal catch (e) {
      // A 401: it had ended already.
      if (e.unauthorized) return;
      if (mounted && e.code == 'foreign_origin') _change(() => leaving.elsewhere = true);
      rethrow;
    }
  }

  void _left(_Leaving leaving) {
    if (!mounted || !identical(leaving, _leaving)) return;
    _change(() {
      _leaving = null;
      if (_door == _Door.leaving) _door = _Door.out;
    });
  }

  Widget _signingOut(_Leaving leaving, VoidCallback? changeNode) => SignOutFlow(
    session: leaving,
    signOut: (givenUp) => _leave(leaving, givenUp),
    onSignedOut: () => _left(leaving),
    timeLimit: _signOutWait,
    brand: signInBrand,
    background: signInBackground,
    strings: SignInStrings(
      signOutHeading: strings.signOut,
      signingOut: strings.signingOut,
      signOutFailed: leaving.elsewhere ? strings.signOutElsewhere : strings.signOutNotDone,
      retry: strings.tryAgain,
    ),
    frame: (context, panel) => nodeFrame(panel, onChangeNode: changeNode),
  );

  /// Whether the node at [base] may be asked who the browser is: not while a sign-out there has not succeeded, whose
  /// page shows again instead.
  bool _mayAsk(Uri base) {
    if (_leaving?.session.base != base) return true;
    _change(() {
      _startAtAddress = false;
      _door = _Door.leaving;
    });
    return false;
  }

  void _changeNode() => _change(() {
    _startAtAddress = true;
    _door = _Door.out;
  });

  /// What every address shows: the catalog's pages once signed in, the door to them until then.
  Widget _draw(BuildContext context) {
    final session = _session;
    if (_door == _Door.signedIn && session != null) {
      return CatalogHome(
        key: ObjectKey(session),
        api: session.api,
        base: session.base,
        layout: _layout,
        registry: widget.registry ?? TargetRegistry.standard(),
        pages: _pages,
        onSignOut: _signOut,
        onSignOutEverywhere: () => _signOut(everywhere: true),
        account: session.name,
        casting: _casting!,
      );
    }
    final changeNode = widget.servedByNode ?? appServedByNode() ? null : _changeNode;
    final Widget door = switch (_door) {
      _Door.asking || _Door.signedIn => const Scaffold(key: ValueKey('asking')),
      _Door.unreachable => _Told(words: strings.nodeUnreachable, onRetry: _resume, onChangeNode: changeNode),
      _Door.leaving => _signingOut(_leaving!, changeNode),
      _Door.out => NodeSignIn(
        key: ValueKey(_notice),
        onSignedIn: _signedIn,
        onUnauthorized: _ended,
        notice: _notice,
        node: _base,
        startAtAddress: _startAtAddress,
        servedByNode: widget.servedByNode,
        makeApi: _makeApi,
        onNode: _mayAsk,
      ),
    };
    // The door's own navigator: its fields and dialogs need an overlay, and it has no address of its own. The tab is
    // named for the app again, not for the page last shown before signing out.
    return Title(
      title: strings.appName,
      color: seed,
      child: Navigator(
        key: const ValueKey('door'),
        pages: [
          MaterialPage<void>(
            key: const ValueKey('door'),
            child: SelectableTextArea(child: door),
          ),
        ],
        onDidRemovePage: (_) {},
      ),
    );
  }

  @override
  Widget build(BuildContext context) => MaterialApp.router(
    title: strings.appName,
    debugShowCheckedModeBanner: false,
    theme: mediaTheme(),
    themeMode: ThemeMode.dark,
    builder: (context, child) => ShellWordsScope(words: const AppShellWords(), child: child!),
    scaffoldMessengerKey: _messenger,
    routerConfig: _router,
  );
}

/// A sign-out the node has not said yes to.
class _Leaving {
  _Leaving(this.session, this.everywhere, this.left);

  final NodeSession session;
  final bool everywhere;

  /// Completes once nothing of the sign-in's plays on a device.
  final Future<void> left;

  /// Whether the node refused it for the address the page is at.
  bool elsewhere = false;
}

/// Before anyone is signed in: what the node did, in [words], and a way to ask it again.
class _Told extends StatelessWidget {
  const _Told({required this.words, required this.onRetry, required this.onChangeNode});

  final String words;

  final VoidCallback onRetry;

  /// The way to another node's address; none where the node served the app.
  final VoidCallback? onChangeNode;

  @override
  Widget build(BuildContext context) => Scaffold(
    body: Center(
      child: Padding(
        padding: const EdgeInsets.all(24),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Semantics(liveRegion: true, child: Text(words, textAlign: TextAlign.center)),
            const SizedBox(height: 16),
            FilledButton(key: const ValueKey('try-again'), onPressed: onRetry, child: Text(strings.tryAgain)),
            if (onChangeNode != null) TextButton(onPressed: onChangeNode, child: Text(strings.changeNode)),
          ],
        ),
      ),
    ),
  );
}

/// An address the app has no page for, or an item gone or out of the person's view: it says so, with a way home.
class NotHere extends StatelessWidget {
  const NotHere({super.key, required this.onHome});

  final VoidCallback onHome;

  @override
  Widget build(BuildContext context) => Scaffold(
    appBar: AppBar(),
    body: Center(
      child: Padding(
        padding: const EdgeInsets.all(24),
        child: Column(
          mainAxisSize: MainAxisSize.min,
          children: [
            Text(strings.notHere, textAlign: TextAlign.center),
            const SizedBox(height: 16),
            FilledButton(key: const ValueKey('go-home'), onPressed: onHome, child: Text(strings.goHome)),
          ],
        ),
      ),
    ),
  );
}

/// What the app holds of an item's page or player, which no address carries: the item already read, the items it was
/// opened among, its chapters.
typedef _Held = ({Item item, List<Item> among, List<Chapter> chapters});

/// The node's catalog over [pages]: a section (the home, everything, a library) at the foot, and an item's page, its
/// player or the search over it; search one tap away from each section. The tab's title names the page shown.
class CatalogHome extends StatefulWidget {
  const CatalogHome({
    super.key,
    required this.api,
    required this.layout,
    required this.registry,
    required this.pages,
    required this.casting,
    this.base,
    this.onSignOut,
    this.onSignOutEverywhere,
    this.account,
  });

  final AreytoApi api;

  /// The name of the account signed in, which its menu shows; unknown for a key.
  final String? account;
  final LayoutStore layout;
  final TargetRegistry registry;
  final PageStack<AppRoute> pages;
  final Casting casting;

  /// The node's address, the app's own on the web: where a page opened in a new tab is.
  final Uri? base;
  final VoidCallback? onSignOut;

  /// Ends every sign-in of the account, once the person says so again.
  final VoidCallback? onSignOutEverywhere;

  @override
  State<CatalogHome> createState() => _CatalogHomeState();
}

class _CatalogHomeState extends State<CatalogHome> {
  List<LibraryInfo> _libraries = const [];
  bool _listed = false;
  final GlobalKey<State<ScaffoldShell>> _shell = GlobalKey();

  /// What each section showed last, so that choosing it again shows that, at an address that says so.
  final Map<String, ListState> _lists = {};

  /// The node's types, shared by every section: asked once for the session (this widget lives as long as one), and
  /// again every [_typesWait] while the node could not be asked.
  late Future<Catalog> _types = describedTypes(widget.api, missed: _askTypesLater);
  Catalog? _catalog;
  Timer? _typesAgain;
  static const Duration _typesWait = Duration(seconds: 15);

  void _askTypesLater() {
    if (mounted) _typesAgain = Timer(_typesWait, () => unawaited(_readTypes()));
  }

  Future<void> _readTypes() async {
    try {
      var missed = false;
      final types = await describedTypes(
        widget.api,
        missed: () {
          missed = true;
          _askTypesLater();
        },
      );
      if (!mounted || missed) return;
      setState(() {
        _types = Future.value(types);
        _catalog = types;
      });
    } on ApiRefusal {
      // The node no longer takes the sign-in: the app is told by the client itself.
    }
  }

  PageStack<AppRoute> get _pages => widget.pages;

  /// What the account may do; unknown until the node has said.
  Set<String>? _rights;
  bool _rightsFailed = false;

  Future<void> _readAccount() async {
    if (_rightsFailed) setState(() => _rightsFailed = false);
    try {
      final account = await widget.api.account();
      if (mounted) setState(() => _rights = account.rights.toSet());
    } on ApiRefusal catch (e) {
      if (mounted && !e.unauthorized) setState(() => _rightsFailed = true);
    }
  }

  /// Whether the account may set the server up.
  bool get _manages => _rights?.contains('manage') ?? false;

  void _readLibraries() {
    widget.api.libraries().then(
      (l) {
        if (mounted) {
          setState(() {
            _libraries = l;
            _listed = true;
          });
        }
      },
      onError: (Object _) {
        if (mounted) setState(() => _listed = true);
      },
    );
  }

  @override
  void initState() {
    super.initState();
    _readLibraries();
    unawaited(_readAccount());
    _types.then((c) {
      if (mounted) setState(() => _catalog = c);
    }, onError: (Object _) {});
  }

  @override
  void dispose() {
    _typesAgain?.cancel();
    super.dispose();
  }

  /// Opens [item]: a still straight in the viewer, stepping through the stills of [among]; anything else on its page.
  /// A click with Ctrl or Cmd held opens it in a new tab instead, on the web.
  Future<void> _open(Item item, {List<Item> among = const []}) async {
    if (kIsWeb && ApartLinks.asked()) return _openApart(context, item);
    if (showsStill(item)) return _play(item, among: among);
    return _pages.push(ItemRoute(item.ref), held: (item: item, among: const <Item>[], chapters: const <Chapter>[]));
  }

  Future<void> _play(Item item, {List<Item> among = const [], List<Chapter> chapters = const []}) =>
      _pages.push(ItemRoute(item.ref, play: true), held: (item: item, among: among, chapters: chapters));

  void _search() => _pages.push(const SearchRoute());

  void _home() => _pages.showFoot(const SectionRoute(SectionRoute.home));

  /// The address of [route] as the browser reaches it: under the node's address, where the app is mounted.
  Uri? _absolute(AppRoute route) {
    final base = widget.base;
    if (base == null) return null;
    final address = route.address;
    return base.replace(path: '${base.path}${address.path}', query: address.hasQuery ? address.query : null);
  }

  void _openApart(BuildContext context, Item item) {
    final address = _absolute(ItemRoute(item.ref, play: showsStill(item)));
    if (address != null) unawaited(openLink(context, address));
  }

  Future<void> _askEverywhere() async {
    final sure = await showDialog<bool>(
      context: context,
      builder: (dialog) => AlertDialog(
        title: Text(strings.signOutEverywhere),
        content: SelectableTextArea(child: Text(strings.signOutEverywhereAsk)),
        actions: [
          TextButton(onPressed: () => Navigator.of(dialog).pop(false), child: Text(strings.cancel)),
          FilledButton(
            key: const ValueKey('sign-out-everywhere-sure'),
            onPressed: () => Navigator.of(dialog).pop(true),
            child: Text(strings.signOutEverywhere),
          ),
        ],
      ),
    );
    if (sure == true) widget.onSignOutEverywhere?.call();
  }

  void _listChanged(String section, ListState list) {
    _lists[section] = list;
    final foot = _pages.pages.first;
    final shown = SectionRoute(section, list: list);
    if (shown != foot.page) _pages.replace(shown, of: foot);
  }

  ShellSection _section(SectionRoute shown, String id, String title, IconData icon, String query) => ShellSection(
    id: id,
    title: title,
    icon: icon,
    builder: (_) => LibrarySection(
      api: widget.api,
      layout: widget.layout,
      section: id,
      title: title,
      query: query,
      types: _types,
      onOpen: _open,
      list: id == shown.section ? shown.list : (_lists[id] ?? ListState.none),
      onList: (list) => _listChanged(id, list),
    ),
  );

  Widget _shellOf(SectionRoute shown) => ValueListenableBuilder<bool>(
    valueListenable: widget.casting.showing,
    builder: (context, _, _) => _frameOf(shown, widget.casting.bar()),
  );

  Widget _frameOf(SectionRoute shown, Widget? dock) {
    _lists[shown.section] = shown.list;
    return ScaffoldShell(
      key: _shell,
      dock: dock,
      title: strings.appName,
      layout: widget.layout,
      expandLabel: strings.expandRail,
      collapseLabel: strings.collapseRail,
      selected: shown.section,
      onSelected: (id) => _pages.showFoot(SectionRoute(id, list: _lists[id] ?? ListState.none)),
      primary: ShellAction(
        key: const ValueKey('search'),
        title: strings.search,
        icon: Icons.search,
        onPressed: _search,
      ),
      actions: [
        ShellAction.menu(
          key: const ValueKey('account'),
          title: strings.account(widget.account),
          icon: Icons.account_circle_outlined,
          header: strings.signedInAs(widget.account),
          menu: [
            ShellMenuEntry(
              key: const ValueKey('devices'),
              title: strings.devices,
              icon: Icons.devices,
              onSelected: () => _pages.push(const DevicesRoute()),
            ),
            if (_manages)
              ShellMenuEntry(
                key: const ValueKey('settings'),
                title: strings.settings,
                icon: Icons.settings_outlined,
                onSelected: () => _pages.push(const SettingsRoute()),
              ),
            if (widget.onSignOut != null)
              ShellMenuEntry(
                key: const ValueKey('sign-out'),
                title: strings.signOut,
                icon: Icons.logout,
                onSelected: widget.onSignOut!,
              ),
            if (widget.onSignOutEverywhere != null)
              ShellMenuEntry(
                key: const ValueKey('sign-out-everywhere'),
                title: strings.signOutEverywhere,
                icon: Icons.devices_other,
                onSelected: _askEverywhere,
              ),
          ],
        ),
      ],
      sections: [
        ShellSection(
          id: SectionRoute.home,
          title: strings.home,
          icon: Icons.home_outlined,
          selectedIcon: Icons.home_rounded,
          builder: (_) => _listed
              ? HomeSection(
                  key: ValueKey(_libraries),
                  api: widget.api,
                  libraries: _libraries,
                  types: _types,
                  onOpen: _open,
                  onPlay: _play,
                )
              : const SizedBox(),
        ),
        _section(shown, SectionRoute.everything, strings.everything, Icons.apps, ''),
        for (final l in _libraries)
          _section(shown, SectionRoute.libraryId(l.id), l.name, Icons.video_library_outlined, l.query),
      ],
    );
  }

  /// Whether [section] is one the app has: the home, everything, or a library the node lists.
  bool _known(String section) =>
      section == SectionRoute.home ||
      section == SectionRoute.everything ||
      _libraries.any((l) => SectionRoute.libraryId(l.id) == section);

  /// The page of [entry]. Its text can be selected and copied, but over a film, a picture or a book ([player]).
  Page<void> _pageOf(StackPage<AppRoute> entry) => switch (entry.page) {
    final SectionRoute s when !_listed && !_known(s.section) => MaterialPage(key: entry.key, child: const Scaffold()),
    final SectionRoute s when !_known(s.section) => MaterialPage(
      key: entry.key,
      child: SelectableTextArea(child: NotHere(onHome: _home)),
    ),
    final SectionRoute s => MaterialPage(
      key: entry.key,
      child: SelectableTextArea(child: _shellOf(s)),
    ),
    ItemRoute(play: false, :final ref) => MaterialPage(
      key: entry.key,
      child: CastingDock(
        casting: widget.casting,
        child: _ItemAt(
          ref: ref,
          entry: entry,
          api: widget.api,
          onHome: _home,
          builder: (held) => SelectableTextArea(
            child: ItemPage(
              item: held.item,
              api: widget.api,
              registry: widget.registry,
              catalog: _catalog,
              onSearch: _search,
              onOpen: _open,
              onPlay: _play,
            ),
          ),
        ),
      ),
    ),
    ItemRoute(play: true, :final ref) => MaterialPage(
      key: entry.key,
      fullscreenDialog: true,
      child: _ItemAt(
        ref: ref,
        entry: entry,
        api: widget.api,
        onHome: _home,
        withState: true,
        builder: (held) => DeferredPage(
          part: _playerPart,
          builder: (_) => player.PlayerPage(
            item: held.item,
            api: widget.api,
            registry: widget.registry,
            chapters: held.chapters,
            set: held.among,
            layout: widget.layout,
            casting: widget.casting,
          ),
        ),
      ),
    ),
    SearchRoute(:final text) => MaterialPage(
      key: entry.key,
      child: CastingDock(
        casting: widget.casting,
        child: SelectableTextArea(
          child: SearchPage(
            api: widget.api,
            types: _types,
            onOpen: _open,
            text: text,
            onText: (t) {
              if (entry.page != SearchRoute(t)) _pages.replace(SearchRoute(t), of: entry);
            },
          ),
        ),
      ),
    ),
    DevicesRoute() => MaterialPage(
      key: entry.key,
      child: CastingDock(
        casting: widget.casting,
        child: SelectableTextArea(
          child: DevicesPage(api: widget.api, onSignOut: widget.onSignOut),
        ),
      ),
    ),
    final SettingsRoute s => MaterialPage(
      key: entry.key,
      child: CastingDock(
        casting: widget.casting,
        child: SelectableTextArea(child: _settingsAt(s, entry)),
      ),
    ),
    UnknownRoute() => MaterialPage(
      key: entry.key,
      child: SelectableTextArea(child: NotHere(onHome: _home)),
    ),
  };

  /// The settings at [route], for whoever may manage; anyone else is told why not.
  Widget _settingsAt(SettingsRoute route, StackPage<AppRoute> entry) {
    if (_manages) {
      return DeferredPage(
        part: _settingsPart,
        builder: (_) => settings.SettingsPage(
          api: widget.api,
          route: route,
          onRoute: (next) => _pages.replace(next, of: entry),
          onLibraries: _readLibraries,
        ),
      );
    }
    return Scaffold(
      appBar: AppBar(),
      body: Center(
        child: switch ((_rights, _rightsFailed)) {
          (null, false) => CircularProgressIndicator(semanticsLabel: strings.loading),
          (null, _) => Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              Text(strings.nodeUnreachable),
              const SizedBox(height: 16),
              FilledButton(onPressed: _readAccount, child: Text(strings.tryAgain)),
            ],
          ),
          _ => Padding(padding: const EdgeInsets.all(24), child: Text(strings.onlyManagers)),
        },
      ),
    );
  }

  /// What the tab is called: the page shown, after the app's name.
  String _title(StackPage<AppRoute> entry) => switch (entry.page) {
    SectionRoute(section: SectionRoute.home) => strings.appName,
    SectionRoute(section: SectionRoute.everything) => strings.titled(strings.everything),
    final SectionRoute s => switch (_libraries.where((l) => SectionRoute.libraryId(l.id) == s.section).firstOrNull) {
      final library? => strings.titled(library.name),
      null => strings.appName,
    },
    ItemRoute() => switch (entry.held as _Held?) {
      final held? => strings.titled(held.item.title ?? strings.untitled),
      null => strings.appName,
    },
    SearchRoute(:final text) => strings.titled(strings.searchTitled(text)),
    DevicesRoute() => strings.titled(strings.devices),
    SettingsRoute() => strings.titled(strings.settings),
    UnknownRoute() => strings.titled(strings.notHere),
  };

  @override
  Widget build(BuildContext context) {
    final stack = _pages.pages;
    final Widget pages = Navigator(
      pages: [for (final e in stack) _pageOf(e)],
      onDidRemovePage: (page) => _pages.removed(page.key!),
    );
    return Title(
      title: _title(stack.last),
      color: seed,
      child: kIsWeb ? ApartLinks(open: _openApart, child: pages) : pages,
    );
  }
}

/// An item's page or player at its address: the item the app already holds, else the one the node answers for [ref].
/// One gone, or out of the person's view, says so with a way home.
class _ItemAt extends StatefulWidget {
  const _ItemAt({
    required this.ref,
    required this.entry,
    required this.api,
    required this.onHome,
    required this.builder,
    this.withState = false,
  });

  final String ref;
  final StackPage<AppRoute> entry;
  final AreytoApi api;
  final VoidCallback onHome;
  final Widget Function(_Held held) builder;

  /// Whether the person's state of the item is read with it: a player begins at their place, and one begun without it
  /// would write over it.
  final bool withState;

  @override
  State<_ItemAt> createState() => _ItemAtState();
}

class _ItemAtState extends State<_ItemAt> {
  Object? _failed;

  @override
  void initState() {
    super.initState();
    if (widget.entry.held == null) _read();
  }

  Future<void> _read() async {
    setState(() => _failed = null);
    try {
      final reading = widget.withState ? widget.api.state(widget.ref) : null;
      // Where the item itself does not come, that is what is said.
      reading?.ignore();
      final detail = await widget.api.item(widget.ref);
      final state = await reading;
      if (!mounted) return;
      // The stack tells of it, so the page is drawn and the tab named for the item.
      widget.entry.held = (
        item: state == null ? detail.item : detail.item.listed(state: state),
        among: const <Item>[],
        chapters: const <Chapter>[],
      );
    } on ApiRefusal catch (e) {
      if (mounted && !e.unauthorized) setState(() => _failed = e);
    }
  }

  @override
  Widget build(BuildContext context) {
    final held = widget.entry.held as _Held?;
    if (held != null) return widget.builder(held);
    return switch (_failed) {
      null => Scaffold(appBar: AppBar()),
      ApiRefusal(status: 0 || >= 500) => Scaffold(
        appBar: AppBar(),
        body: Center(
          child: Column(
            mainAxisSize: MainAxisSize.min,
            children: [
              Text(strings.nodeUnreachable),
              const SizedBox(height: 16),
              FilledButton(onPressed: _read, child: Text(strings.tryAgain)),
            ],
          ),
        ),
      ),
      _ => NotHere(onHome: widget.onHome),
    };
  }
}
