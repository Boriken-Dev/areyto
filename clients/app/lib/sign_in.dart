import 'package:caney/sign_in.dart';
import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import 'api/api.dart';
import 'api/http_api.dart';
import 'strings.dart';

/// Makes the client for a node at [base] holding [key].
typedef ApiFactory = AreytoApi Function(Uri base, String key);

AreytoApi _http(Uri base, String key) => HttpAreytoApi(base: base, key: key);

/// Signs in to a node: its address first, then caney's sign-in screen. The node accepts bearer keys only, so the
/// screen's password is the account's key, checked by reading the node's libraries with it.
class NodeSignIn extends StatefulWidget {
  const NodeSignIn({super.key, required this.onSignedIn, this.makeApi = _http, this.node});

  final ValueChanged<AreytoApi> onSignedIn;
  final ApiFactory makeApi;

  /// The node's address to start from; on the web, the page's own origin when unset.
  final Uri? node;

  @override
  State<NodeSignIn> createState() => _NodeSignInState();
}

class _NodeSignInState extends State<NodeSignIn> {
  late final TextEditingController _address = TextEditingController(
    text: (widget.node ?? (kIsWeb ? Uri.base.replace(path: '', query: '', fragment: '') : null))?.toString() ?? '',
  );
  Uri? _base;
  AreytoApi? _signedIn;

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

  Future<SignInResult> _key(String account, String key) async {
    final api = widget.makeApi(_base!, key.trim());
    try {
      await api.libraries();
    } on ApiRefusal catch (e) {
      return SignInRefused(e.status == 0 ? strings.unreachable(e.message) : strings.keyRefused);
    }
    _signedIn = api;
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
      methods: [SignInMethod(SignInMethodKind.password, strings.keyMethod)],
      callbacks: SignInCallbacks(password: _key, startAgain: () => setState(() => _base = null)),
      brand: SignInBrand(name: strings.appName),
      onSignedIn: () {
        final api = _signedIn;
        if (api != null) widget.onSignedIn(api);
      },
    );
  }
}
