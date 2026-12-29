import 'dart:async';
import 'dart:js_interop';
import 'dart:js_interop_unsafe';
import 'dart:ui_web' as ui_web;

import 'package:flutter/rendering.dart' show PlatformViewHitTestBehavior;
import 'package:flutter/widgets.dart';
import 'package:web/web.dart' as web;

import '../api/models.dart';
import '../player/control.dart';
import '../player/sizes.dart';
import '../players/shown_size.dart';
import '../strings.dart';
import 'platform_viewers.dart';

/// The browser's media elements: whatever it plays of sound and pictures that move.
final PlatformViewers viewers = _BrowserViewers();

/// The seconds a player holds before it moves to a larger size.
const _aheadToMoveUp = 10;

/// hls.js, which plays a playlist and moves between its sizes: served beside the page, and loaded when first needed.
@JS('Hls')
extension type _Hls._(JSObject _) implements JSObject {
  external factory _Hls(JSObject config);
  external static bool isSupported();
  external void loadSource(String url);
  external void attachMedia(web.HTMLMediaElement element);
  external void on(String event, JSFunction listener);
  external void startLoad(double at);
  external void destroy();
  external JSArray<_Level> get levels;
  external double get bandwidthEstimate;
  external set startLevel(int level);

  /// The size of what is asked for from now on; -1 leaves it to the player.
  external set loadLevel(int level);

  /// As [loadLevel], and what is held of another size is dropped from the next segment on.
  external set nextLevel(int level);
  external set autoLevelCapping(int level);
}

/// One size as hls.js holds it.
extension type _Level._(JSObject _) implements JSObject {
  external int get height;
  external int get bitrate;
}

Future<bool>? _hls;

/// Whether hls.js is here and works in this browser. A node without the file answers the page in its place, which is
/// no script: `Hls` is then not there after loading.
Future<bool> _hlsLoaded() => _hls ??= () {
  final loaded = Completer<bool>();
  void done(web.Event _) {
    if (!loaded.isCompleted) loaded.complete(globalContext.has('Hls') && _Hls.isSupported());
  }

  final script = web.HTMLScriptElement()
    ..src = 'hls.js'
    ..addEventListener('load', done.toJS)
    ..addEventListener('error', done.toJS);
  web.document.head!.append(script);
  return loaded.future;
}();

class _BrowserViewers implements PlatformViewers {
  late final web.HTMLVideoElement _asked = web.HTMLVideoElement();

  bool _says(String format) => _asked.canPlayType(format).isNotEmpty;

  @override
  bool hosts(String? format) {
    final family = (format ?? '').split('/').first.toLowerCase();
    return family == 'video' || family == 'audio';
  }

  @override
  bool plays(String? format) => hosts(format) && _says(format!);

  @override
  late final List<String> takes = takesOf(
    _says,
    // Browsers that play no playlist whole still say they may: where hls.js can play, what it plays by is asked.
    playlists: globalContext.has('MediaSource')
        ? (type) => web.MediaSource.isTypeSupported(type)
        : _says(playlistFormat)
        ? _says
        : null,
  );

  @override
  int? get linkKbps => _link.kbps;

  @override
  Widget player(
    String url, {
    String? format,
    Duration? start,
    PositionCallback? onPosition,
    MediaControl? control,
    ValueChanged<String>? onFailed,
    List<PlaySize> sizes = const [],
  }) => _MediaView(
    url: url,
    format: format ?? '',
    playlist: isPlaylist(format),
    sizes: sizes,
    start: start,
    onPosition: onPosition,
    control: control,
    onFailed: onFailed,
  );
}

final _Link _link = _Link();

/// What the link to the node carried last, kept by the browser over visits.
class _Link {
  static const String _key = 'areyto.link';

  int? _kbps;

  // A browser may refuse the page its storage; what was measured then lasts as long as the page.
  int? get kbps {
    if (_kbps != null) return _kbps;
    try {
      return _kbps = int.tryParse(web.window.localStorage.getItem(_key) ?? '');
    } catch (_) {
      return null;
    }
  }

  set kbps(int? value) {
    if (value == null || value <= 0 || value == _kbps) return;
    _kbps = value;
    try {
      web.window.localStorage.setItem(_key, '$value');
    } catch (_) {}
  }
}

/// A media element over a url, stopped and let go of when this leaves the page.
class _MediaView extends StatefulWidget {
  const _MediaView({
    required this.url,
    required this.format,
    required this.playlist,
    required this.sizes,
    this.start,
    this.onPosition,
    this.control,
    this.onFailed,
  });

  final String url;
  final String format;

  /// Whether the url is a playlist's, which hls.js plays wherever it can.
  final bool playlist;

  /// The sizes the playlist holds, the smallest first; empty for one of one size.
  final List<PlaySize> sizes;
  final Duration? start;
  final PositionCallback? onPosition;
  final MediaControl? control;
  final ValueChanged<String>? onFailed;

  @override
  State<_MediaView> createState() => _MediaViewState();
}

class _MediaViewState extends State<_MediaView> {
  static int _made = 0;

  final String _type = 'areyto-media-${_made++}';
  web.HTMLMediaElement? _element;
  _Hls? _player;
  bool _over = false;

  /// What a failure of the element says.
  String _why = strings.playFailed;

  @override
  void initState() {
    super.initState();
    ui_web.platformViewRegistry.registerViewFactory(_type, (int _) => _element = _make());
  }

  @override
  void dispose() {
    _over = true;
    _player?.destroy();
    // Without a source the element lets go of the connection it reads by.
    _element
      ?..pause()
      ..removeAttribute('src')
      ..load();
    super.dispose();
  }

  void _failed(String why) {
    if (!_over) widget.onFailed?.call(why);
  }

  web.HTMLMediaElement _make() {
    final sound = widget.format.toLowerCase().startsWith('audio/');
    final web.HTMLMediaElement element = sound ? web.HTMLAudioElement() : web.HTMLVideoElement();
    // Else Chrome lays a cast button of its own over the picture, where the player's Back is.
    element.disableRemotePlayback = true;
    final start = widget.start, control = widget.control, onPosition = widget.onPosition;
    void on(String event, void Function() then) => element.addEventListener(
      event,
      (web.Event _) {
        if (!_over) then();
      }.toJS,
    );
    Duration at() => Duration(milliseconds: (element.currentTime * 1000).round());
    Duration? length() {
      final d = element.duration;
      return d.isFinite && d > 0 ? Duration(milliseconds: (d * 1000).round()) : null;
    }

    // hls.js is told where to begin itself, so it asks for nothing before that.
    if (start != null && start > Duration.zero) {
      on('loadedmetadata', () => _player != null ? null : element.currentTime = start.inMilliseconds / 1000);
    }
    if (control != null) {
      void tell() => control.report(position: at(), duration: length(), playing: !element.paused);
      for (final event in ['timeupdate', 'play', 'pause', 'ended', 'durationchange', 'loadedmetadata']) {
        on(event, tell);
      }
      // `resize` follows the picture's size, as when a player moves between several.
      for (final event in ['loadedmetadata', 'resize']) {
        on(event, () => control.reportPicture(shownSize(element)));
      }
      control.attach(
        play: () => element.play(),
        pause: () => element.pause(),
        seek: (to) => element.currentTime = to.inMilliseconds / 1000,
        // Before the element has read its stream it stands at no place of the item's.
        now: () => _over || element.readyState == 0 ? null : at(),
      );
    }
    if (onPosition != null) {
      on('timeupdate', () => onPosition(at(), !element.paused, length()));
      on('pause', () => onPosition(at(), false, length()));
      // A stream whose length the browser never learned still ends: its end is its length.
      on('ended', () => onPosition(at(), false, length() ?? at()));
    }
    on('error', () => _failed(_why));
    element
      ..controls = control == null
      ..autoplay = true;
    element.style
      ..width = '100%'
      ..height = '100%';
    widget.playlist ? unawaited(_listed(element, start)) : element.src = widget.url;
    return element;
  }

  Future<void> _listed(web.HTMLMediaElement element, Duration? start) async {
    final scripted = await _hlsLoaded();
    if (_over) return;
    if (!scripted) {
      if (element.canPlayType(playlistFormat).isEmpty) return _failed(strings.noPlaylistPlayer);
      // The browser may say yes to a playlist and then not play what is in it, for want of hls.js.
      if (!globalContext.has('Hls')) _why = strings.noPlaylistPlayer;
      element.src = widget.url;
      return;
    }
    final at = (start?.inMilliseconds ?? 0) / 1000, sizes = widget.sizes, control = widget.control;
    final config = JSObject()
      ..['startPosition'] = at.toJS
      ..['autoStartLoad'] = false.toJS;
    // Until it has measured, the player takes the link for what it carried last.
    if (_link.kbps case final int kbps) config['abrEwmaDefaultEstimate'] = (kbps * 1000).toJS;
    final player = _player = _Hls(config);
    void on(String event, void Function(JSObject data) then) => player.on(
      event,
      (JSAny? _, JSObject data) {
        if (!_over) then(data);
      }.toJS,
    );
    on('hlsError', (data) {
      if (data['fatal'].dartify() == true) _failed(strings.playFailed);
    });
    on('hlsManifestParsed', (_) {
      final levels = player.levels.toDart;
      if (levels.length > 1 && sizes.isNotEmpty) {
        final first = startingSize(sizes, _link.kbps);
        if (first != null) player.startLevel = _levelOf(first, levels);
        control?.movesBetween((size) {
          if (size == null) {
            player.loadLevel = -1;
          } else {
            player.nextLevel = _levelOf(size, player.levels.toDart);
          }
        });
      }
      player.startLoad(at);
    });
    // A node makes a segment when it is asked for, so one of a size just moved to is long in starting. That wait is not
    // the link's: hls.js, which measures the link after this, is given the time from the first byte on.
    on('hlsFragLoaded', (data) {
      final loading = ((data['frag'] as JSObject)['stats'] as JSObject)['loading'] as JSObject;
      loading['start'] = loading['first'];
    });
    on('hlsFragBuffered', (data) {
      _link.kbps = player.bandwidthEstimate ~/ 1000;
      // The player moves up only with enough in hand to sit that wait out; it moves down whenever it has to.
      final held = element.buffered;
      final ahead = held.length == 0 ? 0 : held.end(held.length - 1) - element.currentTime;
      final level = ((data['frag'] as JSObject)['level'] as JSNumber).toDartInt;
      player.autoLevelCapping = ahead < _aheadToMoveUp ? level : -1;
    });
    on('hlsLevelSwitched', (data) {
      final levels = player.levels.toDart, level = (data['level'].dartify() as num?)?.toInt() ?? -1;
      if (level < 0 || level >= levels.length || levels.length < 2) return;
      control?.reportSize(sizes.where((size) => _levelOf(size, levels) == level).firstOrNull);
    });
    player
      ..loadSource(widget.url)
      ..attachMedia(element);
  }

  /// Which of [levels] is [size]: of those nearest to its lines, the one nearest to its rate. The player orders them
  /// its own way, and leaves out what the browser does not play.
  static int _levelOf(PlaySize size, List<_Level> levels) {
    var best = 0;
    (int, int) off(int i) => ((levels[i].height - size.height).abs(), (levels[i].bitrate - size.rateKbps * 1000).abs());
    for (var i = 1; i < levels.length; i++) {
      final (lines, rate) = off(i);
      final (leastLines, leastRate) = off(best);
      if (lines < leastLines || (lines == leastLines && rate < leastRate)) best = i;
    }
    return best;
  }

  // With the app's own controls, taps go to them and not to the element.
  @override
  Widget build(BuildContext context) => HtmlElementView(
    viewType: _type,
    hitTestBehavior: widget.control == null
        ? PlatformViewHitTestBehavior.opaque
        : PlatformViewHitTestBehavior.transparent,
  );
}
