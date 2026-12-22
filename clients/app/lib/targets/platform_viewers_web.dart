import 'dart:js_interop';
import 'dart:ui_web' as ui_web;

import 'package:flutter/rendering.dart' show PlatformViewHitTestBehavior;
import 'package:flutter/widgets.dart';
import 'package:web/web.dart' as web;

import '../player/control.dart';
import 'platform_viewers.dart';

/// The browser's media elements: whatever it plays of sound and pictures that move.
final PlatformViewers viewers = _BrowserViewers();

class _BrowserViewers implements PlatformViewers {
  int _made = 0;

  @override
  bool plays(String? format) {
    if (format == null) return false;
    final family = format.split('/').first.toLowerCase();
    if (family != 'video' && family != 'audio') return false;
    return web.HTMLVideoElement().canPlayType(format).isNotEmpty;
  }

  @override
  Widget player(String url, {String? format, Duration? start, PositionCallback? onPosition, MediaControl? control}) {
    final type = 'areyto-media-${_made++}';
    final sound = (format ?? '').toLowerCase().startsWith('audio/');
    ui_web.platformViewRegistry.registerViewFactory(type, (int _) {
      final web.HTMLMediaElement element = sound ? web.HTMLAudioElement() : web.HTMLVideoElement();
      Duration at() => Duration(milliseconds: (element.currentTime * 1000).round());
      if (start != null && start > Duration.zero) {
        element.addEventListener(
          'loadedmetadata',
          (web.Event _) {
            element.currentTime = start.inMilliseconds / 1000;
          }.toJS,
        );
      }
      Duration? length() {
        final d = element.duration;
        return d.isFinite && d > 0 ? Duration(milliseconds: (d * 1000).round()) : null;
      }

      if (control != null) {
        void tell(web.Event _) => control.report(position: at(), duration: length(), playing: !element.paused);
        for (final event in ['timeupdate', 'play', 'pause', 'ended', 'durationchange', 'loadedmetadata']) {
          element.addEventListener(event, tell.toJS);
        }
        control.attach(
          play: () => element.play(),
          pause: () => element.pause(),
          seek: (to) => element.currentTime = to.inMilliseconds / 1000,
        );
      }
      if (onPosition != null) {
        element
          ..addEventListener('timeupdate', ((web.Event _) => onPosition(at(), !element.paused, length())).toJS)
          ..addEventListener('pause', ((web.Event _) => onPosition(at(), false, length())).toJS)
          // A stream whose length the browser never learned still ends: its end is its length.
          ..addEventListener('ended', ((web.Event _) => onPosition(at(), false, length() ?? at())).toJS);
      }
      element
        ..src = url
        ..controls = control == null
        ..autoplay = true;
      element.style
        ..width = '100%'
        ..height = '100%';
      return element;
    });
    // With the app's own controls, taps go to them and not to the element.
    return HtmlElementView(
      viewType: type,
      hitTestBehavior: control == null ? PlatformViewHitTestBehavior.opaque : PlatformViewHitTestBehavior.transparent,
    );
  }
}
