import 'package:flutter/widgets.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../language.dart';
import '../player/desk.dart';
import 'settings.dart';
import 'subtitle_tracks.dart';

/// What the open player starts each item with: what the account prefers, and over it what was picked since the player
/// opened. It goes when the player does.
class PlayStart {
  PlayStart(AreytoApi api) : preferences = _read(api);

  /// The account's preferences; those of nothing set where the node does not give them.
  final Future<PlayPreferences> preferences;

  /// The language of the sound picked, when one was.
  String? sound;

  /// Whether subtitles were picked, and which: none is Off.
  ({SubtitleChoice? choice})? subtitles;

  /// The subtitles picked last that were not Off.
  SubtitleChoice? shownLast;

  static Future<PlayPreferences> _read(AreytoApi api) async {
    try {
      return PlayPreferences.of(await api.send('GET', '/api/v1/account/settings'));
    } on Exception {
      return const PlayPreferences();
    }
  }

  /// The node's answer for [pick], and the pick it answers: where the sound wanted is not the one the item gives by
  /// itself, that one is asked for.
  Future<(Playback, PlayPick)> answerFor(PlayPick pick, Future<Playback> Function(PlayPick pick) ask) async {
    final wanted = sound ?? (await preferences).sound;
    final answer = await ask(pick);
    if (wanted == null || pick.original || pick.sound != null) return (answer, pick);
    final tracks = answer.sounds;
    final same = [
      for (var i = 0; i < tracks.length; i++)
        if (sameLanguage(tracks[i].language, wanted)) i,
    ];
    final given = tracks.indexWhere((t) => t.isDefault);
    if (same.isEmpty || same.contains(given < 0 ? 0 : given)) return (answer, pick);
    final asked = PlayPick(sound: same.first, height: pick.height, size: pick.size);
    return (await ask(asked), asked);
  }

  /// Takes in what a person picked in the player's menu, over what [answer] offered.
  void picked(PlayPick before, PlayPick now, Playback? answer) {
    final at = now.sound;
    if (at == null || at == before.sound || answer == null || at >= answer.sounds.length) return;
    sound = answer.sounds[at].language ?? sound;
  }
}

/// Gives the players under it what they start with.
class PlayStartScope extends InheritedWidget {
  const PlayStartScope({super.key, required this.start, required super.child});

  final PlayStart start;

  static PlayStart? maybeOf(BuildContext context) =>
      context.dependOnInheritedWidgetOfExactType<PlayStartScope>()?.start;

  @override
  bool updateShouldNotify(PlayStartScope old) => old.start != start;
}
