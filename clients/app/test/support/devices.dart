import 'dart:async';

import 'package:areyto_app/api/api.dart';
import 'package:areyto_app/api/models.dart';

import 'fake_api.dart';

const Destination living = Destination(id: 'living', name: 'Living room', kind: 'receiver', shape: 'screen');
const Destination kitchen = Destination(id: 'kitchen', name: 'Kitchen', kind: 'receiver', shape: 'speaker');

Offer castOffer(Destination at) =>
    Offer(target: 'cast', title: 'Cast', mode: 'cast', destination: at, fit: const Fit(plays: true));

/// A session as the made-up node holds it; a test changes it as a device would.
class Held {
  Held(this.item, this.destination, {this.state = 'paused', this.positionMs = 0, this.yours = true});

  final String item;
  final Destination destination;
  final bool yours;
  String state;
  int positionMs;
  bool away = false;
}

/// A made-up node with devices to play on: what is sent to one stands paused at its place, takes commands and is
/// stopped.
class DeviceApi extends FakeApi {
  DeviceApi({super.items, super.offers});

  /// The sessions, by id.
  final Map<String, Held> held = {};

  /// Every `/play` asked, as (item, destination, start, paused).
  final List<(String, String, Duration?, bool)> plays = [];

  /// Why the node refuses a play, when it does.
  String? refusing;

  /// Holds back the answer to a play until it completes.
  Completer<void>? sending;

  bool unreachable = false;
  int _made = 0;

  @override
  Future<String> play(
    String ref, {
    required String target,
    String destination = '',
    Duration? start,
    bool paused = false,
  }) async {
    asked.add('play $ref $destination');
    plays.add((ref, destination, start, paused));
    await sending?.future;
    if (refusing case final why?) throw ApiRefusal(400, why);
    final at = [living, kitchen].firstWhere((d) => d.id == destination);
    held.removeWhere((_, h) => h.destination.id == destination);
    final id = 's${++_made}';
    held[id] = Held(ref, at, state: paused ? 'paused' : 'playing', positionMs: start?.inMilliseconds ?? 0);
    return id;
  }

  @override
  Future<List<Offer>> targets(String ref) async {
    asked.add('targets $ref');
    return offers;
  }

  @override
  Future<List<TargetSession>> sessions() async {
    if (unreachable) throw const ApiRefusal(0, 'no route');
    return [
      for (final MapEntry(key: id, value: h) in held.entries)
        TargetSession(
          session: id,
          item: h.item,
          target: 'cast',
          destination: h.destination,
          yours: h.yours,
          state: TargetState(
            state: h.state,
            positionMs: h.positionMs,
            durationMs: 6000000,
            can: h.away ? const [] : const ['play', 'pause', 'seek', 'stop'],
            away: h.away,
          ),
        ),
    ];
  }

  @override
  Future<void> command(String session, String name, [Object? value]) async {
    asked.add(value == null ? 'command $session $name' : 'command $session $name $value');
    final h = held[session] ?? (throw const ApiRefusal(404, 'no session'));
    switch (name) {
      case 'play':
        h.state = 'playing';
      case 'pause':
        h.state = 'paused';
      case 'seek':
        h.positionMs = value! as int;
    }
  }

  @override
  Future<void> stop(String session) async {
    asked.add('stop $session');
    if (held.remove(session) == null) throw const ApiRefusal(404, 'no session');
  }
}
