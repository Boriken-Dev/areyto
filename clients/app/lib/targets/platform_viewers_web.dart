import 'dart:ui_web' as ui_web;

import 'package:flutter/widgets.dart';
import 'package:web/web.dart' as web;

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
  Widget player(String url, {String? format}) {
    final type = 'areyto-media-${_made++}';
    final sound = (format ?? '').toLowerCase().startsWith('audio/');
    ui_web.platformViewRegistry.registerViewFactory(type, (int _) {
      final web.HTMLMediaElement element = sound ? web.HTMLAudioElement() : web.HTMLVideoElement();
      element
        ..src = url
        ..controls = true
        ..autoplay = true;
      element.style
        ..width = '100%'
        ..height = '100%';
      return element;
    });
    return HtmlElementView(viewType: type);
  }
}
