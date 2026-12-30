import 'package:caney/sign_in.dart';
import 'package:coqui_access/sign_in.dart';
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

/// Signs in to one areyto node through coqui-access's [SignInClient], and hands what it reads to caney's flow: the
/// reasons are the node's words as they come.
class NodeSignInBackend extends SignInBackend {
  NodeSignInBackend({
    required this.base,
    required this.makeApi,
    required this.onUnauthorized,
    required this.cookie,
    this.keyPrefix = 'ck_',
  });

  /// The reasons given for an answer that is no [SignInReply]: a node that answers as nodes did before it, one that
  /// answers a kind made since, and something else at the address.
  static const String olderNode = 'older_node', newerNode = 'newer_node', noSignIn = 'no_sign_in';

  final Uri base;
  final ApiFactory makeApi;
  final VoidCallback onUnauthorized;
  final bool cookie;
  final String keyPrefix;

  late final AreytoApi _guest = makeApi(base, null, () {});
  late final SignInClient _client = SignInClient(send: _send);
  late bool _cookie = cookie;

  /// The session built by the sign-in that succeeded.
  NodeSession? session;

  @override
  Set<SignInMethodKind> get kinds => const {SignInMethodKind.password, SignInMethodKind.certificate};

  Future<Object?> _send(SignInRequest request) async {
    final (status, answer) = await _guest.signIn(request, cookie: _cookie);
    if (answer is! Map) return answer;
    return switch (answer['kind']) {
      'done' || 'more' || 'refused' => answer,
      null => throw SignInDenied(_older(status, answer) ? olderNode : noSignIn),
      String() => throw const SignInDenied(newerNode),
      _ => answer,
    };
  }

  /// Whether [answer], of no kind, is an older node's: what it offered or gave, or that it has no such route. An
  /// address with a path of its own answers that too when the path is wrong.
  bool _older(int status, Map<Object?, Object?> answer) => switch (status) {
    >= 200 && < 300 => answer.containsKey('methods') || answer.containsKey('token'),
    404 || 405 => base.path.isEmpty || base.path == '/',
    _ => false,
  };

  @override
  Future<SignInOffer?> offer() async {
    final reply = await _client.offer();
    switch (reply) {
      case SignInReplyDone(:final data):
        _start(data);
        return null;
      case SignInReplyMore():
        return _offer(reply);
      case SignInReplyRefused():
        throw _refused(reply);
    }
  }

  @override
  Future<SignInAnswer> password(String account, String password) {
    final key = password.trim();
    if (key.startsWith(keyPrefix)) return _key(key);
    return _signIn(() => _client.password(account, password));
  }

  @override
  Future<SignInAnswer> certificate() => _signIn(_client.certificate);

  Future<SignInAnswer> _key(String key) async {
    // A 401 here is a refused key, not an active session ending.
    var checking = true;
    final api = makeApi(base, key, () {
      if (!checking) onUnauthorized();
    });
    try {
      await api.libraries();
    } on ApiRefusal catch (e) {
      return SignInDenied(switch (e.status) {
        401 => 'key_refused',
        0 => 'unreachable',
        >= 500 => 'unavailable',
        _ => 'unknown',
      });
    } finally {
      checking = false;
    }
    session = NodeSession(api: api, base: base);
    return const SignInDone();
  }

  Future<SignInAnswer> _signIn(Future<SignInReply> Function() ask) async {
    try {
      var reply = await ask();
      // A node with no public URL of its own sets no cookie: keep the token in memory instead.
      if (_cookie && reply is SignInReplyRefused && reply.reason == 'foreign_origin') {
        _cookie = false;
        reply = await ask();
      }
      switch (reply) {
        case SignInReplyDone(:final data):
          _start(data);
          return const SignInDone();
        case SignInReplyMore():
          return SignInMore(_offer(reply));
        case SignInReplyRefused():
          return _refused(reply);
      }
    } on SignInDenied catch (why) {
      return why;
    }
  }

  /// Holds the session [data] tells of. Somebody signed in already is so by the browser's cookie, and gets no token.
  void _start(Object? data) {
    final f = Fields.of(data);
    session = NodeSession(
      api: makeApi(base, _cookie ? null : f.maybeText('token'), onUnauthorized),
      base: base,
      lasts: f.map['seconds'] == null ? null : Duration(seconds: f.integer('seconds')),
      name: f.maybeText('name'),
      cookie: _cookie,
    );
  }

  static SignInOffer _offer(SignInReplyMore more) => SignInOffer(
    methods: more.methods,
    next: more.next,
    endsIn: more.endsInS == null ? null : Duration(seconds: more.endsInS!),
    setup: switch (more.setup) {
      'allowed' => SignInSetup.allowed,
      'administrator' => SignInSetup.administrator,
      _ => null,
    },
    certificate: more.certificate,
    passwordTab: strings.passwordTab,
  );

  /// A [SignInHeld] or a [SignInDenied]: caney takes either as an answer, and thrown by [offer].
  static SignInAnswer _refused(SignInReplyRefused refused) {
    final seconds = refused.againInS ?? 0;
    return seconds > 0 ? SignInHeld(seconds, reason: refused.reason) : SignInDenied(refused.reason);
  }
}
