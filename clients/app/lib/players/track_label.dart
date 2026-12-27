import '../api/models.dart';
import '../language.dart';
import '../strings.dart';

/// A sound track for a person: its language, its name, its codec and its channels, none said twice: tracks are often
/// all named by their channels alone, `Surround 5.1`.
String trackLabel(MediaTrack track, int at) {
  final name = track.name?.trim() ?? '';
  final said = name.toLowerCase();
  final language = languageName(track.language);
  final channels = track.layout ?? (track.channels == null ? null : strings.channelCount(track.channels!));
  final parts = [
    if (language != null && !said.contains(language.toLowerCase())) language,
    if (name.isNotEmpty) name,
    ?track.codecName ?? track.codec?.toUpperCase(),
    if (channels != null && !said.contains(channels.toLowerCase())) channels,
  ];
  return parts.isEmpty ? strings.soundTrack(at + 1) : parts.join(' · ');
}
