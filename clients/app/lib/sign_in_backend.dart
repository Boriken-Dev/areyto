import 'dart:async';

import 'package:caney/sign_in.dart';
import 'package:caney_access/caney_access.dart';
import 'package:flutter/foundation.dart';

import 'api/api.dart';
import 'api/models.dart' show Fields;
import 'strings.dart';

/// Makes the client for a node at [base] sending [token] (a key, or a sign-in's token) as its bearer, or none where the
/// browser's cookie signs the page in; it calls [onUnauthorized] when the node stops accepting either.
typedef ApiFactory = AreytoApi Function(Uri base, String? token, void Function() onUnauthorized);

/// A node signed in to: the client, where the node is, and how long the sign-in lasts (none for a key).
class NodeSession {
  const NodeSession({
    required this.api,
    required this.base,
    this.lasts,
    this.name,
    this._signedIn,
    this.cookie = false,
  });

  final AreytoApi api;
  final Uri base;

  /// How long the sign-in lasts from when it was answered; `null` for a key, which lasts until it is removed.
  final Duration? lasts;

  /// The account's name, as the node answered it.
  final String? name;

  final bool? _signedIn;

  /// Whether the browser holds the sign-in, as the node's cookie: it outlives this session, until the node takes it back.
  final bool cookie;

  /// Whether this is a sign-in the node can end, as opposed to a key.
  bool get signedIn => _signedIn ?? lasts != null;
}

/// Adapts the node's transport and sessions to the shared sign-in flow.
class NodeSignInBackend {
  NodeSignInBackend({required this.base, required this.makeApi, required this.onUnauthorized, required this._cookie});

  late final flow = AccessSignIn(
    address: base,
    send: _send,
    onDone: _keep,
    kinds: const {SignInMethodKind.password, SignInMethodKind.certificate},
    passwordTab: strings.passwordTab,
    // The node can hold a password attempt before it asks the accounts.
    timeLimit: const Duration(seconds: 90),
  );

  /// The reasons given for an answer that is no [SignInReply]: a node that answers as nodes did before it, one that
  /// answers a kind made since, and something else at the address.
  static const String olderNode = 'older_node', newerNode = 'newer_node', noSignIn = 'no_sign_in';

  final Uri base;
  final ApiFactory makeApi;
  final VoidCallback onUnauthorized;
  late final AreytoApi _guest = makeApi(base, null, () {});
  bool _cookie;

  /// The session built by the sign-in that succeeded.
  NodeSession? session;

  Future<Object?> _send(SignInRequest request, Future<void> givenUp) async {
    if (request case SignInRequest(call: SignInCall.password, body: {'password': final String secret})) {
      final key = secret.trim();
      if (key.startsWith('ck_')) return _checkKey(key, givenUp);
    }
    if (request.call == SignInCall.startAgain) {
      // Only the browser can hold a session from a reply the app never kept.
      if (_cookie) {
        try {
          await _guest.signOut(cancel: givenUp);
        } on ApiRefusal catch (error) {
          if (!error.unauthorized) rethrow;
        }
      }
      return null;
    }

    var abandoned = false;
    unawaited(givenUp.then<void>((_) => abandoned = true));
    var (status, answer) = await _guest.signIn(request, givenUp: givenUp, cookie: _cookie);
    if (answer case {'kind': 'refused', 'reason': 'foreign_origin'}
        when !abandoned && _cookie && request.call != SignInCall.offer) {
      _cookie = false;
      (status, answer) = await _guest.signIn(request, givenUp: givenUp);
    }
    return switch (answer) {
      {'kind': 'done' || 'more' || 'refused'} => answer,
      {'kind': String()} => _refusal(newerNode),
      final Map map when map['kind'] == null && _older(status, map) => _refusal(olderNode),
      // A proxy's 5xx page while the node restarts is no answer of a node, not another service.
      _ when status >= 500 => throw ApiRefusal(status, '$status'),
      _ => _refusal(noSignIn),
    };
  }

  bool _older(int status, Map<Object?, Object?> answer) => switch (status) {
    >= 200 && < 300 => answer.containsKey('methods') || answer.containsKey('token'),
    404 || 405 => base.path.isEmpty || base.path == '/',
    _ => false,
  };

  static Map<String, Object?> _refusal(String reason) => {'kind': 'refused', 'reason': reason};

  Future<Object?> _checkKey(String key, Future<void> givenUp) async {
    // A 401 here is a refused key, not an active session ending.
    var checking = true;
    final api = makeApi(base, key, () {
      if (!checking) onUnauthorized();
    });
    try {
      await api.libraries(cancel: givenUp);
    } on ApiRefusal catch (e) {
      return _refusal(switch (e.status) {
        401 => 'key_refused',
        0 => 'unreachable',
        >= 500 => 'unavailable',
        _ => 'unknown',
      });
    } finally {
      checking = false;
    }
    return {'kind': 'done', 'data': NodeSession(api: api, base: base)};
  }

  Future<void> _keep(Object? data) async {
    session = await Future.sync(() => _sessionFrom(data)).timeout(const Duration(seconds: 10));
  }

  NodeSession _sessionFrom(Object? data) {
    if (data is NodeSession) return data;
    final f = Fields.of(data);
    return NodeSession(
      api: makeApi(base, _cookie ? null : f.maybeText('token'), onUnauthorized),
      base: base,
      lasts: f.map['seconds'] == null ? null : Duration(seconds: f.integer('seconds')),
      name: f.maybeText('name'),
      cookie: _cookie,
    );
  }
}
