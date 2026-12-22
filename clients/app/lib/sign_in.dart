import 'package:caney/sign_in.dart';
import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import 'api/api.dart';
import 'api/http_api.dart';
import 'api/models.dart';
import 'document_base.dart';
import 'strings.dart';

/// Makes the client for a node at [base] sending [token] (a key, or a sign-in's token) as its bearer; it calls
/// [onUnauthorized] when the node stops accepting the token.
typedef ApiFactory = AreytoApi Function(Uri base, String token, void Function() onUnauthorized);

/// Signs in to a node at [base] with an account's name and password.
typedef PasswordSignIn = Future<SignInAnswer> Function(Uri base, String name, String password);

/// The node's HTTP API at [base], sending [token].
AreytoApi httpApi(Uri base, String token, void Function() onUnauthorized) =>
    HttpAreytoApi(base: base, token: token, onUnauthorized: onUnauthorized);

/// A node signed in to: the client, where the node is, and how long the sign-in lasts (none for a key).
class NodeSession {
  const NodeSession({required this.api, required this.base, this.lasts, this.name});

  final AreytoApi api;
  final Uri base;

  /// How long the token lasts from when it was answered; `null` for a key, which lasts until it is removed.
  final Duration? lasts;

  /// The account's name, as the node answered it.
  final String? name;

  /// Whether this is a sign-in the node can end, as opposed to a key.
  bool get signedIn => lasts != null;
}

/// Signs in to a node: its address first, then caney's sign-in screen.
class NodeSignIn extends StatefulWidget {
  const NodeSignIn({
    super.key,
    required this.onSignedIn,
    this.makeApi = httpApi,
    this.signIn = signInWithPassword,
    this.node,
    this.notice,
    this.onUnauthorized,
  });

  /// What a key starts with, as the node makes them; anything else in the password field is a password.
  static const String keyPrefix = 'ck_';

  final ValueChanged<NodeSession> onSignedIn;

  /// Called when the node stops accepting the session's token: a key removed, a sign-in lapsed or ended.
  final VoidCallback? onUnauthorized;
  final ApiFactory makeApi;
  final PasswordSignIn signIn;

  /// The node's address; the screen starts at the sign-in when given. On the web the document's base is taken (the origin and the prefix the app is mounted under).
  final Uri? node;

  /// Why sign-in is asked again (a sign-in that lapsed), shown above the button.
  final String? notice;

  @override
  State<NodeSignIn> createState() => _NodeSignInState();
}

class _NodeSignInState extends State<NodeSignIn> {
  // A web build is served by its node, so its base is that node.
  late final Uri? _given = widget.node ?? (kIsWeb ? documentNode() : null);
  late final TextEditingController _address = TextEditingController(text: _given?.toString() ?? '');
  late Uri? _base = _given;
  NodeSession? _signedIn;

  @override
  void dispose() {
    _address.dispose();
    super.dispose();
  }

  void _continue() {
    final text = _address.text.trim().replaceAll(RegExp(r'/+$'), '');
    final uri = Uri.tryParse(text.contains('://') ? text : 'http://$text');
    if (uri == null || uri.host.isEmpty) return;
    setState(() => _base = uri.replace(query: null, fragment: null));
  }

  /// A key is taken as the bearer once the node accepts it; a password is exchanged for a sign-in's token. A 401 is
  /// a refusal; any other failure is thrown, for the screen's own failure notice.
  Future<SignInResult> _password(String account, String secret) async {
    final base = _base!;
    final refused = widget.onUnauthorized ?? () {};
    final key = secret.trim();
    if (key.startsWith(NodeSignIn.keyPrefix)) {
      final api = widget.makeApi(base, key, refused);
      try {
        await api.libraries();
      } on ApiRefusal catch (e) {
        if (e.unauthorized) return SignInRefused(strings.keyRefused);
        rethrow;
      }
      _signedIn = NodeSession(api: api, base: base);
      return const SignedIn();
    }
    final SignInAnswer answer;
    try {
      answer = await widget.signIn(base, account, secret);
    } on ApiRefusal catch (e) {
      if (e.unauthorized) return SignInRefused(strings.passwordRefused);
      rethrow;
    }
    _signedIn = NodeSession(
      api: widget.makeApi(base, answer.token, refused),
      base: base,
      lasts: Duration(seconds: answer.seconds),
      name: answer.name,
    );
    return const SignedIn();
  }

  @override
  Widget build(BuildContext context) {
    if (_base == null) {
      return Scaffold(
        body: Center(
          child: ConstrainedBox(
            constraints: const BoxConstraints(maxWidth: 420),
            child: Padding(
              padding: const EdgeInsets.all(24),
              child: Column(
                mainAxisSize: MainAxisSize.min,
                children: [
                  Text(strings.appName, style: Theme.of(context).textTheme.headlineMedium),
                  const SizedBox(height: 24),
                  TextField(
                    controller: _address,
                    keyboardType: TextInputType.url,
                    decoration: InputDecoration(labelText: strings.node),
                    onSubmitted: (_) => _continue(),
                  ),
                  const SizedBox(height: 16),
                  FilledButton(onPressed: _continue, child: Text(strings.connect)),
                ],
              ),
            ),
          ),
        ),
      );
    }
    return SignInScreen(
      methods: [SignInMethod(SignInMethodKind.password, strings.passwordMethod)],
      callbacks: SignInCallbacks(password: _password, startAgain: () => setState(() => _base = null)),
      brand: SignInBrand(name: strings.appName),
      strings: SignInStrings(password: strings.passwordOrKey),
      notice: widget.notice == null ? null : SignInNotice(message: widget.notice!, error: false),
      onSignedIn: () {
        final session = _signedIn;
        if (session != null) widget.onSignedIn(session);
      },
    );
  }
}
