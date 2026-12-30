import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/targets/element.dart';
import 'package:areyto_app/targets/system.dart';
import 'package:caney/playback.dart';
import 'package:caney_player/caney_player.dart';
import 'package:caney_player/testing.dart';
import 'package:flutter_test/flutter_test.dart';

/// The players the app made under a test, each a stand-in the test drives; the newest last.
class Players {
  final List<StandInPlayer> made = [];

  StandInPlayer get last => made.last;
}

/// Has the app play through stand-ins, on a device that says [plays] of each way (yes to all when null) and reads
/// playlists with [lists].
Players standInPlayers({Plays Function(Packaging, String?)? plays, bool lists = true}) {
  final players = Players();
  addTearDown(
    standIn(
      player: () {
        final player = StandInPlayer();
        players.made.add(player);
        return player;
      },
      plays: plays ?? (_, _) => Plays.yes,
      use: (packaging) => PackagingUse(reads: lists || packaging == Packaging.file),
    ),
  );
  return players;
}

/// What the app still asks of the browser's element, as a test sees it.
class FakeElement extends PictureElement {
  final List<PictureHost> quieted = [];
  Duration? at;

  @override
  void noRemote(PictureHost host) => quieted.add(host);

  @override
  Duration? now(PictureHost host) => at;
}

extension Driven on StandInPlayer {
  /// What was asked of it, but for what is asked about its picture.
  List<String> get told => [
    for (final ask in asked)
      if (ask != 'details') ask,
  ];

  /// Shows [choice] in [phase], offering what a player would there.
  void shows(
    PlaybackChoice choice, {
    PlayerPhase phase = PlayerPhase.playing,
    Duration? length = const Duration(minutes: 100),
    List<PlayerSize> sizes = const [],
    PlayerSize? size,
    bool silenced = false,
  }) {
    reaches(length == null ? null : PlayerStretch(Duration.zero, length));
    show(
      PlayerState(
        phase: phase,
        way: wayFor(choice),
        length: length,
        sizes: sizes,
        size: size,
        silenced: silenced,
        can: {
          if (phase != PlayerPhase.playing) PlayerAction.play,
          if (phase != PlayerPhase.paused) PlayerAction.pause,
          if (length != null) PlayerAction.seek,
          if (sizes.isNotEmpty) PlayerAction.hold,
        },
      ),
    );
  }

  /// Every way failed, the last as [last] says.
  void fails(PlayerFailure last) => show(PlayerState(phase: PlayerPhase.failed, way: last.way, failures: [last]));
}
