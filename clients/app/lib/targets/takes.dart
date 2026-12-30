import 'package:caney_player/caney_player.dart';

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

/// What the node is told a player plays, by asking it with [plays] each format with one codec at a time; with
/// [playlists], the same of what a playlist's segments hold.
Future<List<String>> takesOf(
  Future<Plays> Function(Packaging packaging, String? codecs) plays, {
  required bool playlists,
}) async {
  Future<bool> yes(Packaging packaging, String type) async => await plays(packaging, type) != Plays.no;

  Future<String?> of(String container, String asked, Packaging packaging) async {
    final codecs = <String>[];
    for (final (said, checked) in _codecs) {
      var all = true;
      for (final codec in checked) {
        all = all && await yes(packaging, '$asked; codecs="$codec"');
      }
      if (all) codecs.addAll(said);
    }
    return codecs.isEmpty ? null : '$container; codecs="${codecs.join(',')}"';
  }

  return [
    for (final container in _containers) ?await of(container, container, Packaging.file),
    for (final format in _plain)
      if (await yes(Packaging.file, format)) format,
    if (playlists) ?await of(playlistFormat, 'video/mp4', Packaging.hls),
  ];
}
