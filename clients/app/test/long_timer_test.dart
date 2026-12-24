import 'dart:async';

import 'package:areyto_app/long_timer.dart';
import 'package:flutter_test/flutter_test.dart';

/// Runs [body] with its timers held: each is recorded with its wait and fires when the test says.
List<(Duration, void Function())> held(void Function() body) {
  final timers = <(Duration, void Function())>[];
  runZoned(
    body,
    zoneSpecification: ZoneSpecification(
      createTimer: (self, parent, zone, wait, fire) {
        timers.add((wait, () => zone.run(fire)));
        return parent.createTimer(zone, const Duration(days: 1), () {})..cancel();
      },
    ),
  );
  return timers;
}

void main() {
  test('a month is waited out in turns no longer than a browser keeps, and ends once', () {
    var ended = 0;
    final timers = held(() => LongTimer(const Duration(days: 30), () => ended++));
    var waited = Duration.zero;
    for (var i = 0; i < timers.length; i++) {
      final (wait, fire) = timers[i];
      expect(wait.inMilliseconds, lessThan(1 << 31), reason: 'a browser fires a longer one at once');
      expect(ended, 0);
      waited += wait;
      fire();
    }
    expect(waited, const Duration(days: 30));
    expect(ended, 1);
  });
}
