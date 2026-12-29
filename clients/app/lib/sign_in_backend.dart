import 'package:caney/sign_in.dart';
import 'package:flutter/foundation.dart';

import 'api/api.dart';
import 'api/models.dart' as node_api show SignInAnswer, SignInMethods;

/// Makes the client for a node at [base] sending [token] (a key, or a sign-in's token) as its bearer, or none where the
/// browser's cookie signs the page in; it calls [onUnauthorized] when the node stops accepting either.
typedef ApiFactory = AreytoApi Function(Uri base, String? token, void Function() onUnauthorized);

/// A node signed in to: the client, where the node is, and how long the sign-in lasts (none for a key).
class NodeSession {
  const NodeSession({required this.api, required this.base, this.lasts, this.name, this._signedIn});

  final AreytoApi api;
  final Uri base;

  /// How long the sign-in lasts from when it was answered; `null` for a key, which lasts until it is removed.
  final Duration? lasts;

  /// The account's name, as the node answered it.
  final String? name;

  final bool? _signedIn;

  /// Whether this is a sign-in the node can end, as opposed to a key.
  bool get signedIn => _signedIn ?? lasts != null;
}

/// Calls one areyto node's sign-in routes and turns its answers and refusals into caney's [SignInOffer] and
/// [SignInAnswer].
class NodeSignInBackend extends SignInBackend {
  NodeSignInBackend({
    required this.base,
    required this.makeApi,
    required this.onUnauthorized,
    required this.cookie,
    this.keyPrefix = 'ck_',
  });

  final Uri base;
  final ApiFactory makeApi;
  final VoidCallback onUnauthorized;
  final bool cookie;
  final String keyPrefix;

  late final AreytoApi _guest = makeApi(base, null, () {});

  /// The session built by the sign-in that succeeded.
  NodeSession? session;

  static const Set<String> _supported = {'password', 'certificate'};

  @override
  Future<SignInOffer> offer() async {
    final node_api.SignInMethods? offered;
    try {
      offered = await _guest.signInMethods();
    } on ApiRefusal catch (e) {
      // An older node without GET /api/v1/sign-in answers 404 or 405.
      if (e.status == 404 || e.status == 405) return const SignInOffer(methods: ['password']);
      if (e.status == 0) rethrow;
      throw _refusal(e);
    }
    if (offered == null) return const SignInOffer(methods: ['password']);
    if (offered.methods.isEmpty) return const SignInOffer(methods: []);
    final methods = [
      for (final method in offered.methods)
        if (_supported.contains(method)) method,
    ];
    // Keep "node offers only methods this app does not know" apart from "node offers nothing".
    if (methods.isEmpty) return const SignInOffer(methods: ['unsupported']);
    return SignInOffer(methods: methods, certificate: offered.certificate);
  }

  @override
  Future<SignInAnswer> password(String account, String password) {
    final key = password.trim();
    if (key.startsWith(keyPrefix)) return _key(key);
    return _signIn((wantCookie) => _guest.signInWithPassword(account, password, cookie: wantCookie));
  }

  @override
  Future<SignInAnswer> certificate() => _signIn((wantCookie) => _guest.signInWithCertificate(cookie: wantCookie));

  Future<SignInAnswer> _key(String key) async {
    // A 401 here is a refused key, not an active session ending.
    var checking = true;
    final api = makeApi(base, key, () {
      if (!checking) onUnauthorized();
    });
    try {
      await api.libraries();
    } on ApiRefusal catch (e) {
      return e.unauthorized ? const SignInDenied('key_refused') : _refusal(e);
    } finally {
      checking = false;
    }
    session = NodeSession(api: api, base: base);
    return const SignInDone();
  }

  Future<SignInAnswer> _signIn(Future<node_api.SignInAnswer> Function(bool cookie) submit) async {
    var wantsCookie = cookie;
    node_api.SignInAnswer answer;
    try {
      try {
        answer = await submit(wantsCookie);
      } on ApiRefusal catch (e) {
        // A node with no public URL of its own sets no cookie: keep the token in memory instead.
        if (!wantsCookie || e.code != 'foreign_origin') rethrow;
        wantsCookie = false;
        answer = await submit(false);
      }
    } on ApiRefusal catch (e) {
      return _refusal(e);
    }
    session = NodeSession(
      api: makeApi(base, wantsCookie ? null : answer.token, onUnauthorized),
      base: base,
      lasts: Duration(seconds: answer.seconds),
      name: answer.name,
    );
    return const SignInDone();
  }

  static SignInAnswer _refusal(ApiRefusal error) {
    if (error.status == 429 || error.code == 'too_many_tries') {
      final seconds = error.retryAfter?.inSeconds ?? 0;
      return seconds > 0 ? SignInHeld(seconds) : const SignInDenied('too_many_attempts');
    }
    if (error.code == 'busy' && (error.retryAfter?.inSeconds ?? 0) > 0) {
      return SignInHeld(error.retryAfter!.inSeconds, reason: 'unavailable');
    }
    return SignInDenied(switch (error.code) {
      'expired' => 'certificate_expired',
      'unpinned' => 'certificate_not_enrolled',
      'no_certificate' || 'not_offered' || 'unavailable' || 'disabled' => error.code!,
      'busy' => 'unavailable',
      'unauthorized' => 'failed',
      _ when error.status == 0 => 'node_unreachable',
      _ when error.unauthorized => 'failed',
      _ when error.status >= 500 => 'unavailable',
      _ => 'unknown',
    });
  }
}
