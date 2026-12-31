import '../api/models.dart';
import '../language.dart';
import 'settings.dart';
import 'subtitle_words.dart';

/// One subtitle track the node offers of an item.
class SubtitleTrack {
  const SubtitleTrack({
    required this.id,
    required this.path,
    this.units,
    this.language,
    this.name,
    this.forced = false,
    this.hearing = false,
    this.isDefault = false,
    this.beside = false,
  });

  factory SubtitleTrack.of(OutputOffer offer) {
    final m = Fields(offer.measures);
    return SubtitleTrack(
      id: '${offer.provider}:${offer.key}',
      path: offer.path,
      units: offer.units,
      language: m.maybeText('language'),
      name: m.maybeText('name'),
      forced: m.flag('forced'),
      hearing: m.flag('hearing_impaired'),
      isDefault: m.flag('default'),
      beside: offer.beside != null,
    );
  }

  /// What tells it from the item's other tracks.
  final String id;

  /// Where its first unit is read.
  final String path;

  /// How many units it has, when the node says.
  final int? units;
  final String? language;
  final String? name;
  final bool forced;
  final bool hearing;
  final bool isDefault;

  /// Whether it is a file that lies with the item's.
  final bool beside;

  /// Where unit [n] is read.
  String unit(int n) => path.replaceFirst(RegExp(r'unit=0(?=&|$)'), 'unit=$n');
}

/// The language [code] names, whatever region it is of, so that two spellings of one compare equal.
String? _spoken(String? code) => languageName(code?.split(RegExp('[-_]')).first);

/// What a person chose, as the next item is matched to it: the language, and whether forced and for the hard of hearing.
class SubtitleChoice {
  const SubtitleChoice({required this.language, this.forced = false, this.hearing = false});

  SubtitleChoice.of(SubtitleTrack track)
    : this(language: track.language ?? '', forced: track.forced, hearing: track.hearing);

  final String language;
  final bool forced;
  final bool hearing;

  /// The track of [tracks] that fits best: one of this language with the same marks, else its default one, else its
  /// first; none when no track is of this language.
  SubtitleTrack? among(List<SubtitleTrack> tracks) {
    final same = [
      for (final t in tracks)
        if (_spoken(t.language) == _spoken(language)) t,
    ];
    final marked = [
      for (final t in same)
        if (t.forced == forced && t.hearing == hearing) t,
    ];
    final from = marked.isEmpty ? same : marked;
    return from.where((t) => t.isDefault).firstOrNull ?? from.firstOrNull;
  }
}

/// The forced track of [tracks] in the language [sound] names; none when the language is not known.
SubtitleTrack? forcedFor(List<SubtitleTrack> tracks, String? sound) {
  final spoken = _spoken(sound);
  if (spoken == null) return null;
  final found = [
    for (final t in tracks)
      if (t.forced && _spoken(t.language) == spoken) t,
  ];
  return found.where((t) => t.isDefault).firstOrNull ?? found.where((t) => !t.hearing).firstOrNull ?? found.firstOrNull;
}

/// The track of [tracks] that shows as an item starts with the sound of [sound], by what [preferences] ask. The
/// language a person reads is that preferred of subtitles, else of the sound.
SubtitleTrack? startingTrack(List<SubtitleTrack> tracks, String? sound, PlayPreferences preferences) {
  final chosen = preferences.subtitles;
  final mine = chosen ?? preferences.sound;
  final wanted = mine == null ? null : SubtitleChoice(language: mine).among(tracks);
  final forced = forcedFor(tracks, sound);
  return switch (preferences.show) {
    SubtitlesShown.never => null,
    SubtitlesShown.always =>
      chosen != null
          ? wanted ?? forced
          : wanted ??
                tracks.where((t) => t.isDefault).firstOrNull ??
                tracks.where((t) => !t.forced).firstOrNull ??
                tracks.firstOrNull,
    SubtitlesShown.other =>
      mine != null && _spoken(sound) != null && !sameLanguage(sound, mine) ? wanted ?? forced : forced,
  };
}

/// What each of [tracks] is called in the list: its language, its name and its marks, none said twice; those that would
/// read alike are numbered.
List<String> trackNames(List<SubtitleTrack> tracks) {
  String of(SubtitleTrack t) {
    final name = t.name?.trim() ?? '';
    final said = name.toLowerCase();
    bool unsaid(String words) => !said.contains(words.toLowerCase());
    final language = languageName(t.language);
    final parts = [
      if (language != null && unsaid(language)) language,
      if (name.isNotEmpty) name,
      if (t.forced && unsaid(subtitleWords.forced)) subtitleWords.forced,
      if (t.hearing && unsaid(subtitleWords.hearing)) subtitleWords.hearing,
      if (t.beside) subtitleWords.beside,
    ];
    if (language == null && name.isEmpty) parts.insert(0, subtitleWords.unknownLanguage);
    return parts.join(' · ');
  }

  final names = [for (final t in tracks) of(t)];
  final many = <String, int>{};
  for (final name in names) {
    many[name] = (many[name] ?? 0) + 1;
  }
  final numbered = <String, int>{};
  return [
    for (final name in names)
      if (many[name] == 1) name else '$name · ${numbered[name] = (numbered[name] ?? 0) + 1}',
  ];
}
