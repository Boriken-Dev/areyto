import 'package:caney/playback.dart';
import 'package:web/web.dart' as web;

web.HTMLMediaElement? _element(PictureHost host) => switch (host.picture) {
  ElementPicture(:final element) => element as web.HTMLMediaElement,
  _ => null,
};

void noRemote(PictureHost host) => _element(host)?.disableRemotePlayback = true;

Duration? now(PictureHost host) {
  final element = _element(host);
  if (element == null || element.readyState == 0) return null;
  return Duration(microseconds: (element.currentTime * 1e6).round());
}
