import 'dart:async';

import 'package:caney/appearance.dart' show AppWords;
import 'package:caney_player/caney_player.dart';
import 'package:caney_player/elsewhere_widgets.dart';
import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../players/node_device.dart';
import '../strings.dart';
import 'here.dart';
import 'holder.dart';

/// The [ElsewhereHost] of [casting], made where there is none yet.
ElsewhereHost castHost(Casting casting) => (casting.devices ??= ElsewhereHost(casting)) as ElsewhereHost;

/// Caney's [PlayElsewhere] over this node: the devices an item's cast offers name, the player of whichever page is
/// open, and the sessions of the device held, asked every second while the app is shown.
class ElsewhereHost extends ChangeNotifier implements Devices, PlayerPages {
  ElsewhereHost(this.casting) {
    elsewhere = PlayElsewhere<String>.over(
      search: _search,
      here: _here(),
      phase: _phase,
      open: (ref, {start, required paused}) => _openOn(ref, start, paused),
      connect: _connect,
      onOpen: casting.onOpen,
      listShown: (shown) {
        if (shown) unawaited(_askAgain());
      },
      onMoved: _said,
      // A slow link takes the node and then the device many seconds.
      patience: const Duration(seconds: 60),
    );
    elsewhere.addListener(_changed);
    _lifecycle = AppLifecycleListener(
      onStateChange: (state) {
        _shown = state == AppLifecycleState.resumed || state == AppLifecycleState.inactive;
        _pace();
        if (_shown) unawaited(_read());
      },
    );
  }

  final Casting casting;
  late final PlayElsewhere<String> elsewhere;

  AreytoApi get _api => casting.api;

  bool _left = false;
  bool _gone = false;

  // The pages.

  final List<PagePlayer> _pages = [];
  PagePlayer? get _current => _pages.lastOrNull;

  /// What the current page's player does.
  final ValueNotifier<PlayerPhase> _phase = ValueNotifier(PlayerPhase.idle);

  /// Loads waiting for the page of their item.
  final Map<String, Completer<PagePlayer>> _awaited = {};

  final Expando<MoveEndpoint<String>> _endpoints = Expando();

  MoveEndpoint<String> _endpointOf(PagePlayer page) => _endpoints[page] ??= MoveEndpoint<String>.player(
    page.player,
    open: (_, {start, required paused}) => page.open(start: start, paused: paused),
  );

  void _followPhase() => _phase.value = _current?.player.state.value.phase ?? PlayerPhase.idle;

  @override
  void attach(PagePlayer page) {
    if (_gone) return;
    _current?.player.state.removeListener(_followPhase);
    _pages.add(page);
    page.player.state.addListener(_followPhase);
    _followPhase();
    _awaited.remove(page.ref)?.complete(page);
  }

  @override
  void detach(PagePlayer page) {
    if (_gone || !_pages.contains(page)) return;
    _current?.player.state.removeListener(_followPhase);
    _pages.remove(page);
    _current?.player.state.addListener(_followPhase);
    // A page goes while the tree is being taken down, when nothing may be told.
    scheduleMicrotask(() {
      if (!_gone) _followPhase();
    });
  }

  @override
  void openHere(PagePlayer page, {Duration? start}) => unawaited(() async {
    await casting.known(page.ref);
    if (_gone || _left || !identical(page, _current)) return;
    _noteAway();
    await elsewhere.openHere(page.ref, start: start);
  }());

  Future<void> _openOn(String ref, Duration? start, bool paused) {
    final page = _current;
    if (page == null || page.ref != ref) return Future.value();
    return page.open(start: start, paused: paused);
  }

  Future<PagePlayer> _pageOf(String ref) {
    if (_current case final page? when page.ref == ref) return Future.value(page);
    final waiting = _awaited[ref] ??= Completer();
    casting.onOpen(ref);
    return waiting.future;
  }

  /// The player here, as a move sees it: each call goes to the page open now.
  MoveEndpoint<String> _here() {
    MoveEndpoint<String>? now() => switch (_current) {
      final page? => _endpointOf(page),
      null => null,
    };
    return MoveEndpoint<String>(
      place: () => now()?.place(),
      load: (ref, place) async => _endpointOf(await _pageOf(ref)).load(ref, place),
      goOn: (ref, {required paused}) => _current?.ref == ref ? now()!.goOn(ref, paused: paused) : strings.playFailed,
      stop: (ref) async {
        final page = _current;
        if (page == null || page.ref != ref) return null;
        page.leaving();
        try {
          return await _endpointOf(page).stop(ref);
        } finally {
          page.left();
        }
      },
      has: (ref) => _current?.ref == ref,
      paused: () => now()?.paused?.call() ?? false,
      silenced: () => now()?.silenced?.call() ?? false,
    );
  }

  /// The item of the current page while it is away, and the player that says where it is.
  (String, ElsewherePlayer?)? _away;

  void _noteAway() {
    final page = _current;
    if (page != null && elsewhere.isElsewhere(page.ref)) {
      final on = elsewhere.current;
      _away = (page.ref, on != null && on.item == page.ref ? on.player : null);
    }
  }

  void _changed() {
    if (_gone) return;
    final page = _current;
    if (page != null) {
      if (elsewhere.isElsewhere(page.ref)) {
        _noteAway();
      } else if (_away case (final ref, final player) when ref == page.ref && !elsewhere.moving) {
        _away = null;
        // It came back with nothing here to show: the page opens it where the device had it, to stand there.
        if (!_left && page.player.state.value.phase == PlayerPhase.idle) {
          final over = player?.state.value.phase == PlayerPhase.ended;
          final start = over ? null : player?.playhead?.position;
          scheduleMicrotask(() {
            if (!_gone && identical(page, _current)) {
              unawaited(elsewhere.openHere(page.ref, start: start, paused: true));
            }
          });
        }
      }
    }
    casting.showing.value = elsewhere.current != null || elsewhere.movingTo != null;
    notifyListeners();
  }

  // The devices.

  final ValueNotifier<DeviceSearch> _search = ValueNotifier(const DeviceSearch());

  /// The cast offers of each item asked, by ref.
  final Map<String, List<Offer>> _offers = {};
  String? _asked;

  /// The target and destination each listed device is.
  final Map<String, (String, String)> _where = {};

  /// Whether [ref] has a device to play on.
  bool castable(String ref) => _offers[ref]?.isNotEmpty ?? false;

  PlayDevice _device(String target, Destination destination, {String title = ''}) {
    final id = '$target/${destination.id}';
    _where[id] = (target, destination.id);
    return PlayDevice(
      id: id,
      name: destination.name.isEmpty ? title : destination.name,
      model: destination.model,
      shape: switch (destination.shape) {
        'screen' => PlayDeviceShape.screen,
        'speaker' => PlayDeviceShape.speaker,
        'group' => PlayDeviceShape.group,
        _ => PlayDeviceShape.other,
      },
      inUse: destination.inUse,
    );
  }

  void _show(String ref, {bool looking = false}) => _search.value = DeviceSearch(
    looking: looking,
    devices: [for (final o in _offers[ref] ?? const <Offer>[]) _device(o.target, o.destination, title: o.title)],
  );

  @override
  void offered(String ref, List<Offer> offers) {
    if (_gone) return;
    _offers[ref] = [
      for (final o in offers)
        if (o.mode == 'cast') o,
    ];
    _asked = ref;
    _show(ref);
    notifyListeners();
  }

  /// The list opened: the targets of the item in view are asked again.
  Future<void> _askAgain() async {
    final ref = _current?.ref ?? _asked;
    if (ref == null) return;
    _show(ref, looking: true);
    try {
      offered(ref, await _api.targets(ref));
    } on ApiRefusal {
      if (!_gone) _show(ref);
    }
  }

  // The device held, and the node's word on it.

  final Set<NodeDevice> _held = {};

  /// The loads the node has not answered.
  final Set<Future<void>> _sending = {};

  /// The session [takeUp] holds, for the device it connects to.
  TargetSession? _resumed;

  DeviceLink<String> _connect(PlayDevice device, String item) {
    final (target, destination) = _where[device.id]!;
    final resumed = _resumed;
    _resumed = null;
    late final NodeDevice node;
    node = NodeDevice(
      api: _api,
      target: target,
      destination: destination,
      held: resumed,
      ask: () => unawaited(_read()),
      released: (device) {
        _held.remove(device);
        _pace();
      },
    );
    _held.add(node);
    _pace();
    if (resumed != null) unawaited(_read());
    return DeviceLink(
      player: node.player,
      // The node takes the device over whatever plays there: who uses it is said, and asked about, before.
      load: (ref, place, {required replace}) {
        final sent = Future.sync(() => node.load(ref, place));
        _sending.add(sent);
        sent.whenComplete(() => _sending.remove(sent));
        return sent;
      },
      stop: node.stop,
    );
  }

  Timer? _tick;
  bool _shown = true;
  bool _reading = false;
  bool _readAgain = false;

  late final AppLifecycleListener _lifecycle;

  void _pace() {
    if (_gone || _held.isEmpty || !_shown) {
      _tick?.cancel();
      _tick = null;
    } else {
      _tick ??= Timer.periodic(const Duration(seconds: 1), (_) => unawaited(_read()));
    }
  }

  Future<void> _read() async {
    if (_reading) {
      _readAgain = true;
      return;
    }
    // Only a session known as the question goes out can be found missing from its answer.
    final asked = <NodeDevice, String>{for (final device in _held) device: ?device.session};
    if (_gone || asked.isEmpty) return;
    _reading = true;
    try {
      final sessions = await _api.sessions();
      for (final MapEntry(key: device, value: session) in asked.entries) {
        if (_held.contains(device) && device.session == session) {
          device.read(sessions.where((s) => s.session == session).firstOrNull);
        }
      }
    } on ApiRefusal {
      for (final MapEntry(key: device, value: session) in asked.entries) {
        if (_held.contains(device) && device.session == session) device.unanswered();
      }
    } finally {
      _reading = false;
    }
    if (_readAgain) {
      _readAgain = false;
      unawaited(_read());
    }
  }

  // The app.

  void _said(MoveResult result, PlayDevice device) {
    final context = casting.messenger.currentContext;
    if (context == null) return;
    final message = moveMessage(
      AppWords.of(context),
      result,
      device: device.name,
      hear: () {
        _current?.player.hear();
        _current?.player.play();
      },
    );
    if (message == null) return;
    final action = message.action;
    final messenger = casting.messenger.currentState;
    messenger?.showSnackBar(
      SnackBar(
        // Not selectable, its button neither: a snack bar comes to covered pages too, which have no layout.
        content: SelectionContainer.disabled(
          child: Row(
            children: [
              Expanded(child: Text(message.text)),
              if (action != null)
                Builder(
                  builder: (context) => TextButton(
                    style: TextButton.styleFrom(
                      foregroundColor:
                          Theme.of(context).snackBarTheme.actionTextColor ??
                          Theme.of(context).colorScheme.inversePrimary,
                    ),
                    onPressed: () {
                      messenger.hideCurrentSnackBar();
                      action.onPressed();
                    },
                    child: Text(action.label),
                  ),
                ),
            ],
          ),
        ),
      ),
    );
  }

  @override
  Widget bar() => ElsewhereBar<String>(elsewhere: elsewhere);

  @override
  Future<void> takeUp(TargetSession session) async {
    String? title;
    try {
      title = (await _api.item(session.item)).item.title;
    } on ApiRefusal {
      // Held all the same, under no name.
    }
    if (_gone || _left) return;
    _resumed = session;
    final device = _device(session.target, session.destination, title: session.target);
    await elsewhere.takeUp(device, session.item, title: title ?? strings.untitled);
    _resumed = null;
  }

  @override
  Future<void> leave() async {
    _left = true;
    await elsewhere.leave();
    // A load still out is ended as the node answers it, which needs the sign-in.
    await Future.wait([..._sending]).timeout(const Duration(seconds: 60), onTimeout: () => const []);
  }

  @override
  void dispose() {
    if (_gone) return;
    _gone = true;
    _current?.player.state.removeListener(_followPhase);
    _pages.clear();
    _tick?.cancel();
    _lifecycle.dispose();
    elsewhere
      ..removeListener(_changed)
      ..dispose();
    _search.dispose();
    _phase.dispose();
    super.dispose();
  }
}
