import 'dart:async';

/// The longest wait given to one timer. A browser counts a timer's milliseconds in 32 signed bits, about 24.8 days, and
/// fires a longer one at once.
const Duration longestWait = Duration(days: 20);

/// A timer for any length of time, a sign-in of a month included: it waits in turns of at most [longestWait].
class LongTimer {
  LongTimer(Duration wait, this._done) {
    _wait(wait);
  }

  final void Function() _done;
  late Timer _turn;

  void _wait(Duration left) =>
      _turn = left > longestWait ? Timer(longestWait, () => _wait(left - longestWait)) : Timer(left, _done);

  void cancel() => _turn.cancel();
}
