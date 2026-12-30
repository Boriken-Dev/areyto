import 'package:caney/sign_in.dart';
import 'package:flutter/foundation.dart';
import 'package:material_ui/material_ui.dart';

import 'api/api.dart';
import 'api/http_api.dart';
import 'node_address.dart';
import 'sign_in_backend.dart';
import 'strings.dart';

export 'sign_in_backend.dart' show ApiFactory, NodeSession, NodeSignInBackend;

/// Finds out whether a node at [base] already takes this client for someone: the browser's cookie, on the web. `null`
/// when it takes it for nobody; a node that cannot be reached throws.
typedef SessionResume = Future<NodeSession?> Function(Uri base, ApiFactory makeApi, void Function() onUnauthorized);

/// The mark and name over every sign-in and sign-out panel.
SignInBrand get signInBrand => SignInBrand(name: strings.appName, mark: const AssetImage('assets/sign-in-ring.png'));

/// What lies behind those panels.
SignInBackground get signInBackground => SignInBackground.svgAsset(
  'assets/sign-in-row.svg',
  fit: BoxFit.fitWidth,
  alignment: Alignment.bottomCenter,
  scrim: 0,
  colours: {
    '#a00001': (scheme) => Color.lerp(scheme.surfaceContainerLow, scheme.primary, 0.17)!,
    '#a00002': (scheme) => Color.lerp(scheme.surfaceContainerLow, scheme.tertiary, 0.20)!,
  },
);

/// A sign-in or sign-out [panel], under the way to another node where there is one.
Widget nodeFrame(Widget panel, {VoidCallback? onChangeNode}) => Scaffold(
  appBar: onChangeNode == null
      ? null
      : AppBar(
          title: TextButton(
            key: const ValueKey('change-node'),
            onPressed: onChangeNode,
            child: Text(strings.changeNode),
          ),
        ),
  body: panel,
);

/// The node's HTTP API at [base], sending [token].
AreytoApi httpApi(Uri base, String? token, void Function() onUnauthorized) =>
    HttpAreytoApi(base: base, token: token, onUnauthorized: onUnauthorized);

/// The sign-in the browser's cookie holds for the node at [base], asked of `GET /api/v1/account`: how long it has left
/// and whose it is. `null` when the node answers 401 (no cookie, or one it no longer takes); any other failure (the node
/// cannot be reached, or answers 5xx) is thrown, which is not "signed out".
Future<NodeSession?> resumeByCookie(Uri base, ApiFactory makeApi, void Function() onUnauthorized) async {
  // A 401 here is the answer asked for, not a sign-in that ended.
  var asking = true;
  final api = makeApi(base, null, () {
    if (!asking) onUnauthorized();
  });
  try {
    final account = await api.account();
    final seconds = account.seconds;
    return NodeSession(
      api: api,
      base: base,
      lasts: seconds == null ? null : Duration(seconds: seconds),
      name: account.name,
      signedIn: account.signedIn,
      cookie: true,
    );
  } on ApiRefusal catch (e) {
    if (e.unauthorized) return null;
    rethrow;
  } finally {
    asking = false;
  }
}

/// Signs in to a node: its address first, then caney's [SignInFlow] over the methods the node offers.
class NodeSignIn extends StatefulWidget {
  const NodeSignIn({
    super.key,
    required this.onSignedIn,
    this.makeApi = httpApi,
    this.node,
    this.startAtAddress = false,
    this.servedByNode,
    this.notice,
    this.onUnauthorized,
    this.cookie = kIsWeb,
    this.onNode,
  });

  final ValueChanged<NodeSession> onSignedIn;

  /// Called when the node stops accepting the session's token: a key removed, a sign-in lapsed or ended.
  final VoidCallback? onUnauthorized;
  final ApiFactory makeApi;

  /// The node's address; the screen starts at the sign-in when given. On the web the document's base is taken (the
  /// origin and the prefix the app is mounted under).
  final Uri? node;

  /// Opens the address step with [node] filled in.
  final bool startAtAddress;

  /// Whether the node served the app, which then offers no way to another node; [appServedByNode] when unset.
  final bool? servedByNode;

  /// Why sign-in is asked again (a sign-in that lapsed), shown above the button.
  final String? notice;

  /// Whether to ask for the browser's cookie on sign-in: on the web.
  /// A key is always a bearer, kept in memory only.
  final bool cookie;

  /// Asked of an address typed in before its node is asked anything; `false` leaves that node alone.
  final bool Function(Uri base)? onNode;

  @override
  State<NodeSignIn> createState() => _NodeSignInState();
}

class _NodeSignInState extends State<NodeSignIn> {
  // A web build is served by its node, so its base is that node.
  late final Uri? _given = widget.node ?? (kIsWeb ? documentNode() : null);
  late final TextEditingController _address = TextEditingController(text: _given?.toString() ?? '');
  late NodeSignInBackend? _backend = widget.startAtAddress || _given == null ? null : _at(_given);
  final _nodes = <Uri, NodeSignInBackend>{};

  // Returning to a node must wait for any cookie cleanup owed by its previous flow.
  NodeSignInBackend _at(Uri base) => _nodes.putIfAbsent(
    base,
    () => NodeSignInBackend(
      base: base,
      makeApi: widget.makeApi,
      onUnauthorized: widget.onUnauthorized ?? () {},
      cookie: widget.cookie,
    ),
  );

  @override
  void dispose() {
    _address.dispose();
    super.dispose();
  }

  void _continue() {
    final text = _address.text.trim().replaceAll(RegExp(r'/+$'), '');
    final base = nodeAt(Uri.tryParse(text.contains('://') ? text : 'http://$text'));
    if (base == null || widget.onNode?.call(base) == false) return;
    setState(() => _backend = _at(base));
  }

  @override
  Widget build(BuildContext context) {
    final backend = _backend;
    if (backend == null) {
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
    final served = widget.servedByNode ?? appServedByNode();
    return SignInFlow(
      backend: backend.flow,
      brand: signInBrand,
      background: signInBackground,
      strings: SignInStrings(
        password: strings.passwordOrKey,
        unreachable: strings.nodeUnreachable,
        certificateMissing: strings.certificateRequired,
      ),
      reasonText: (reason, method) => switch (reason) {
        'key_refused' => strings.keyRefused,
        'certificate_not_enrolled' => strings.certificateNotEnrolled,
        'unreachable' => strings.nodeUnreachable,
        NodeSignInBackend.newerNode => strings.nodeNewer,
        NodeSignInBackend.noSignIn => strings.noSignIn,
        _ => const SignInStrings().refusal(reason, method) ?? const SignInStrings().unknownReason,
      },
      frame: (context, panel) => nodeFrame(panel, onChangeNode: served ? null : () => setState(() => _backend = null)),
      notice: widget.notice == null ? null : SignInNotice(message: widget.notice!, error: false),
      onSignedIn: () {
        final session = backend.session;
        if (session != null) widget.onSignedIn(session);
      },
    );
  }
}
