import '../language.dart';

/// When subtitles show as an item starts.
enum SubtitlesShown { always, other, never }

/// What a person set for themselves about playing, by each player's own schema, as their account keeps it.
Map<String, Object?> playSettingsSchema() => {
  'type': 'object',
  'properties': {
    'sound': {
      'type': 'object',
      'title': 'Sound',
      'properties': {'language': _language},
    },
    'subtitles': {
      'type': 'object',
      'title': 'Subtitles',
      'properties': {
        'language': _language,
        'show': {
          'type': 'string',
          'title': 'Show them',
          'enum': [for (final s in SubtitlesShown.values) s.name],
          'x-enum-labels': {'always': 'Always', 'other': 'Only for another language', 'never': 'Never'},
          'default': SubtitlesShown.other.name,
        },
      },
    },
  },
};

Map<String, Object?> get _language {
  final offered = languagesOffered();
  return {
    'type': 'string',
    'title': 'Preferred language',
    'enum': [for (final (code, _) in offered) code],
    'x-enum-labels': {for (final (code, name) in offered) code: name},
  };
}

/// What an account's record says of how an item starts.
class PlayPreferences {
  const PlayPreferences({this.sound, this.subtitles, this.show = SubtitlesShown.other});

  /// What [record] says; what it does not say, or says otherwise than the schema, is as with nothing set.
  factory PlayPreferences.of(Object? record) {
    Object? said(String player, String key) => switch (record) {
      final Map<Object?, Object?> all => switch (all[player]) {
        final Map<Object?, Object?> own => own[key],
        _ => null,
      },
      _ => null,
    };
    String? text(Object? value) => value is String && value.isNotEmpty ? value : null;
    final show = said('subtitles', 'show');
    return PlayPreferences(
      sound: text(said('sound', 'language')),
      subtitles: text(said('subtitles', 'language')),
      show: SubtitlesShown.values.where((s) => s.name == show).firstOrNull ?? SubtitlesShown.other,
    );
  }

  /// The language preferred of the sound, and of the subtitles.
  final String? sound;
  final String? subtitles;

  final SubtitlesShown show;
}
