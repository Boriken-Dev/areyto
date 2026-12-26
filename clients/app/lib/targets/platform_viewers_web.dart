import 'dart:async';
import 'dart:js_interop';
import 'dart:js_interop_unsafe';
import 'dart:ui_web' as ui_web;

import 'package:flutter/rendering.dart' show PlatformViewHitTestBehavior;
import 'package:flutter/widgets.dart';
import 'package:web/web.dart' as web;

import '../player/control.dart';
import '../strings.dart';
import 'platform_viewers.dart';

/// The browser's media elements: whatever it plays of sound and pictures that move.
final PlatformViewers viewers = _BrowserViewers();

/// hls.js, which plays a playlist through the browser's media source: served beside the page, and loaded when first
/// needed.
@JS('Hls')
extension type _Hls._(JSObject _) implements JSObject {
  external factory _Hls(JSObject config);
  external static bool isSupported();
  external void loadSource(String url);
  external void attachMedia(web.HTMLMediaElement element);
  external void on(String event, JSFunction listener);
  external void destroy();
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

  /// Whether playlists are left to the browser: only where hls.js has no media source to play through, as on an iPhone.
  /// Chrome too says it may play a playlist, and then fails on segments that are transport streams.
  late final bool _playlists = !globalContext.has('MediaSource') && _says(playlistFormat);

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
    playlists: _playlists
        ? _says
        : globalContext.has('MediaSource')
        ? (type) => web.MediaSource.isTypeSupported(type)
        : null,
  );

  @override
  Widget player(
    String url, {
    String? format,
    Duration? start,
    PositionCallback? onPosition,
    MediaControl? control,
    ValueChanged<String>? onFailed,
  }) => _MediaView(
    url: url,
    format: format ?? '',
    script: isPlaylist(format) && !_playlists,
    start: start,
    onPosition: onPosition,
    control: control,
    onFailed: onFailed,
  );
}

/// A media element over a url, stopped and let go of when this leaves the page.
class _MediaView extends StatefulWidget {
  const _MediaView({
    required this.url,
    required this.format,
    required this.script,
    this.start,
    this.onPosition,
    this.control,
    this.onFailed,
  });

  final String url;
  final String format;

  /// Whether hls.js plays it, and not the browser by itself.
  final bool script;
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
    if (start != null && start > Duration.zero && !widget.script) {
      on('loadedmetadata', () => element.currentTime = start.inMilliseconds / 1000);
    }
    if (control != null) {
      void tell() => control.report(position: at(), duration: length(), playing: !element.paused);
      for (final event in ['timeupdate', 'play', 'pause', 'ended', 'durationchange', 'loadedmetadata']) {
        on(event, tell);
      }
      control.attach(
        play: () => element.play(),
        pause: () => element.pause(),
        seek: (to) => element.currentTime = to.inMilliseconds / 1000,
      );
    }
    if (onPosition != null) {
      on('timeupdate', () => onPosition(at(), !element.paused, length()));
      on('pause', () => onPosition(at(), false, length()));
      // A stream whose length the browser never learned still ends: its end is its length.
      on('ended', () => onPosition(at(), false, length() ?? at()));
    }
    on('error', () => _failed(strings.playFailed));
    element
      ..controls = control == null
      ..autoplay = true;
    element.style
      ..width = '100%'
      ..height = '100%';
    widget.script ? _scripted(element, start) : element.src = widget.url;
    return element;
  }

  Future<void> _scripted(web.HTMLMediaElement element, Duration? start) async {
    if (!await _hlsLoaded()) return _failed(strings.noPlaylistPlayer);
    if (_over) return;
    final config = JSObject()..['startPosition'] = ((start?.inMilliseconds ?? 0) / 1000).toJS;
    _player = _Hls(config)
      ..on(
        'hlsError',
        (JSAny? _, JSObject data) {
          if (data['fatal'].dartify() == true) _failed(strings.playFailed);
        }.toJS,
      )
      ..loadSource(widget.url)
      ..attachMedia(element);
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
