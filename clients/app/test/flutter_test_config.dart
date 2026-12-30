import 'dart:async';

import 'package:caney_player/caney_player.dart';
import 'package:caney_player/testing.dart';
import 'package:flutter_test/flutter_test.dart';

/// A test's platform plays nothing, unless the test says with a stand-in what it plays.
Future<void> testExecutable(FutureOr<void> Function() testMain) async {
  setUp(
    () => addTearDown(
      standIn(player: StandInPlayer.new, plays: (_, _) => Plays.no, use: (_) => const PackagingUse(reads: false)),
    ),
  );
  await testMain();
}
