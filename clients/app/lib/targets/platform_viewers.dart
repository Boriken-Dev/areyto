import 'package:flutter/widgets.dart';

import '../api/models.dart';
import '../player/control.dart';

import 'platform_viewers_none.dart' if (dart.library.js_interop) 'platform_viewers_web.dart' as here;

/// The platform's own players the app can host, by what they play: a browser's media element on the web. Media3's
/// view on Android and a desktop engine join this table as they are added.
abstract interface class PlatformViewers {
  /// The table for the platform the app runs on.
  static PlatformViewers get current => here.viewers;

  /// Whether this platform has a player for [format] (a MIME type; `null` when the item names none).
  bool plays(String? format);

  /// Whether this platform has a player for what [format] is of, sound or pictures that move, once the node has
  /// converted it if it must be.
  bool hosts(String? format);

  /// The formats this platform's player says it plays, as the node is told them: each with every codec of it.
  List<String> get takes;

  /// What the link to the node carried when a player last measured it, in kilobits a second; null when none did.
  int? get linkKbps;

  /// The platform's player over [url], a ticketed stream of the node's or the playlist of a converted one, starting at
  /// [start]; it tells [onPosition] where it is as it plays, and when it pauses or ends (`playing` false), and
  /// [onFailed] why it cannot play. Over a playlist of several [sizes] it moves between them by itself, beginning with
  /// one its link carries, says on [control] which plays, and holds the one it is told to. Given [control], it shows no controls of its own and takes that control's commands.
  Widget player(
    String url, {
    String? format,
    Duration? start,
    PositionCallback? onPosition,
    MediaControl? control,
    ValueChanged<String>? onFailed,
    List<PlaySize> sizes = const [],
  });
}

/// The format of a playlist, which converted items are given as.
const String playlistFormat = 'application/vnd.apple.mpegurl';

/// Whether [format] is a playlist's.
bool isPlaylist(String? format) => (format ?? '').split(';').first.trim().toLowerCase() == playlistFormat;

/// A codec as the node is told it, and what a player must say yes to for it: a profile's highest level stands for those
/// under it, and a bare name for every form of a codec, so a player is asked for its deepest pictures too.
const List<(List<String>, List<String>)> _codecs = [
  (['avc1.640034'], ['avc1.640034']),
  (['avc1.4d0034'], ['avc1.4d0034']),
  (['avc1.420034'], ['avc1.420034']),
  (['avc1.6e0034'], ['avc1.6e0034']),
  (['hvc1', 'hev1'], ['hvc1.1.6.L153.B0', 'hvc1.2.4.L153.B0']),
  (['vp9', 'vp09'], ['vp09.00.50.08', 'vp09.02.50.10']),
  (['vp8'], ['vp8']),
  (['av01'], ['av01.0.12M.08', 'av01.0.12M.10']),
  (['mp4a.40.2'], ['mp4a.40.2']),
  (['mp4a.40.5'], ['mp4a.40.5']),
  (['mp4a.40.29'], ['mp4a.40.29']),
  (['mp4a.6b'], ['mp4a.6b']),
  (['mp4a.69'], ['mp4a.69']),
  (['mp3'], ['mp3']),
  (['ac-3'], ['ac-3']),
  (['ec-3'], ['ec-3']),
  (['opus'], ['opus']),
  (['vorbis'], ['vorbis']),
  (['flac'], ['flac']),
  (['alac'], ['alac']),
];

/// The containers a player is asked about with codecs, and those that say all by themselves.
const List<String> _containers = [
  'video/mp4',
  'video/webm',
  'video/x-matroska',
  'video/quicktime',
  'audio/mp4',
  'audio/webm',
  'audio/ogg',
];
const List<String> _plain = ['audio/mpeg', 'audio/flac', 'audio/wav', 'audio/aac'];

/// What the node is told a player plays, by asking it with [plays] each format with one codec at a time; [playlists]
/// answers the same for what a playlist's segments hold, and is null where no playlist is played.
List<String> takesOf(bool Function(String format) plays, {bool Function(String format)? playlists}) {
  String? of(String container, String asked, bool Function(String) plays) {
    final codecs = [
      for (final (said, checked) in _codecs)
        if (checked.every((codec) => plays('$asked; codecs="$codec"'))) ...said,
    ];
    return codecs.isEmpty ? null : '$container; codecs="${codecs.join(',')}"';
  }

  return [
    for (final container in _containers) ?of(container, container, plays),
    for (final format in _plain)
      if (plays(format)) format,
    if (playlists != null) ?of(playlistFormat, 'video/mp4', playlists),
  ];
}

/// Where a player is on its item's clock, whether it is playing, and the item's length when the player knows it.
typedef PositionCallback = void Function(Duration position, bool playing, [Duration? length]);

/// No player of the platform's own.
class NoPlatformViewers implements PlatformViewers {
  const NoPlatformViewers();

  @override
  bool plays(String? format) => false;

  @override
  bool hosts(String? format) => false;

  @override
  List<String> get takes => const [];

  @override
  int? get linkKbps => null;

  @override
  Widget player(
    String url, {
    String? format,
    Duration? start,
    PositionCallback? onPosition,
    MediaControl? control,
    ValueChanged<String>? onFailed,
    List<PlaySize> sizes = const [],
  }) => const SizedBox();
}
