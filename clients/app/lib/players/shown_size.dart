import 'dart:js_interop';
import 'dart:ui' show Size;

import 'package:web/web.dart' as web;

/// The size of the picture [element] shows, in its own pixels; null before it knows it, and for sound.
Size? shownSize(web.HTMLMediaElement element) {
  if (!element.isA<web.HTMLVideoElement>()) return null;
  final video = element as web.HTMLVideoElement;
  final width = video.videoWidth, height = video.videoHeight;
  return width > 0 && height > 0 ? Size(width.toDouble(), height.toDouble()) : null;
}
