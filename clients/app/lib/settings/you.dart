// The person's own account: its name, groups and what they may do, its password or key, and the certificates it signs in
// with.

import 'package:caney/shell.dart'
    show EmptyState, SettingsGroup, SettingsRow, ShellDialog, confirmAction, confirmRemoval, showShellDialog;
import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../strings.dart';
import 'new_key.dart';

/// The certificates of the person's account, and whether one signs anybody in from here.
typedef _Certificates = ({bool taken, List<({String fingerprint, bool presented})> own});

class YouSettings extends StatefulWidget {
  const YouSettings({super.key, required this.api});

  final AreytoApi api;

  @override
  State<YouSettings> createState() => _YouSettingsState();
}

class _YouSettingsState extends State<YouSettings> {
  AccountInfo? _account;
  _Certificates _certificates = (taken: false, own: const []);
  String? _failed;

  static const String _certificatesPath = '/api/v1/account/certificates';

  @override
  void initState() {
    super.initState();
    _read();
  }

  Future<void> _read() async {
    try {
      final account = await widget.api.account();
      // A key is no sign-in, and has no certificates of its own to list.
      final certificates = account.signedIn ? await _readCertificates() : _certificates;
      if (!mounted) return;
      setState(() {
        _failed = null;
        _account = account;
        _certificates = certificates;
      });
    } on ApiRefusal catch (e) {
      if (mounted && !e.unauthorized) setState(() => _failed = e.message);
    }
  }

  Future<_Certificates> _readCertificates() async {
    final answer = Fields.of(await widget.api.send('GET', _certificatesPath));
    return (
      taken: answer.flag('taken'),
      own: answer.list('certificates', (c) {
        final certificate = Fields.of(c);
        return (fingerprint: certificate.text('fingerprint'), presented: certificate.flag('presented'));
      }),
    );
  }

  void _say(String words) => ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(words)));

  Future<void> _changePassword() async {
    final changed = await showShellDialog<bool>(context, builder: (_) => _PasswordDialog(api: widget.api));
    if (changed == true && mounted) _say(strings.yourPasswordChanged);
  }

  Future<void> _newKey() async {
    if (!await confirmAction(context, title: strings.newKeyAsk, action: strings.newKey) || !mounted) return;
    try {
      final key = await widget.api.newKey();
      if (mounted) await showNewKey(context, key);
    } on ApiRefusal catch (e) {
      if (mounted && !e.unauthorized) _say(e.message);
    }
  }

  Future<void> _removeCertificate(String fingerprint) async {
    if (!await confirmRemoval(
          context,
          title: strings.removeCertificateAsk,
          body: strings.removeCertificateBody,
          action: strings.removeCertificate,
        ) ||
        !mounted) {
      return;
    }
    try {
      await widget.api.send('DELETE', '$_certificatesPath/${Uri.encodeComponent(fingerprint)}');
    } on ApiRefusal catch (e) {
      if (mounted && !e.unauthorized) _say(e.message);
    }
    if (mounted) await _read();
  }

  @override
  Widget build(BuildContext context) {
    if (_failed case final why?) {
      return EmptyState(
        title: strings.couldNotRead,
        body: why,
        problem: true,
        actions: [FilledButton(key: const ValueKey('try-again'), onPressed: _read, child: Text(strings.tryAgain))],
      );
    }
    final account = _account;
    if (account == null) return Center(child: CircularProgressIndicator(semanticsLabel: strings.loading));
    final certificates = _certificates;
    return Align(
      alignment: Alignment.topCenter,
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 720),
        child: ListView(
          key: const ValueKey('you-page'),
          padding: const EdgeInsets.all(16),
          children: [
            Text(account.name, style: Theme.of(context).textTheme.headlineSmall),
            Text(strings.accountKind(account.kind)),
            const SizedBox(height: 16),
            SettingsGroup(
              children: [
                SettingsRow(
                  title: strings.groups,
                  description: account.groups.isEmpty ? strings.noGroups : account.groups.join(', '),
                ),
                switch (account.kind) {
                  'password' => SettingsRow(
                    title: strings.changePassword,
                    control: IconButton(
                      key: const ValueKey('change-password'),
                      tooltip: strings.changePassword,
                      icon: const Icon(Icons.password),
                      onPressed: _changePassword,
                    ),
                  ),
                  'key' => SettingsRow(
                    title: strings.newKey,
                    control: IconButton(
                      key: const ValueKey('replace-key'),
                      tooltip: strings.newKey,
                      icon: const Icon(Icons.key),
                      onPressed: _newKey,
                    ),
                  ),
                  _ => SettingsRow(title: strings.password, description: strings.passwordInDirectory),
                },
              ],
            ),
            const SizedBox(height: 16),
            SettingsGroup(
              title: strings.whatYouMayDo,
              children: [
                if (account.may.isEmpty) SettingsRow(title: strings.mayNothing),
                for (final about in account.may) SettingsRow(title: about),
              ],
            ),
            if (certificates.taken || certificates.own.isNotEmpty) ...[
              const SizedBox(height: 16),
              SettingsGroup(
                title: strings.certificates,
                children: [
                  if (certificates.own.isEmpty) SettingsRow(title: strings.noCertificates),
                  for (final certificate in certificates.own)
                    SettingsRow(
                      key: ValueKey('certificate-${certificate.fingerprint}'),
                      title: certificate.fingerprint,
                      description: certificate.presented ? strings.certificatePresented : null,
                      control: IconButton(
                        key: ValueKey('remove-certificate-${certificate.fingerprint}'),
                        tooltip: strings.removeCertificate,
                        icon: const Icon(Icons.delete_outline),
                        onPressed: () => _removeCertificate(certificate.fingerprint),
                      ),
                    ),
                ],
              ),
            ],
          ],
        ),
      ),
    );
  }
}

/// The present password and the new one; `true` once the node took them.
class _PasswordDialog extends StatefulWidget {
  const _PasswordDialog({required this.api});

  final AreytoApi api;

  @override
  State<_PasswordDialog> createState() => _PasswordDialogState();
}

class _PasswordDialogState extends State<_PasswordDialog> {
  final TextEditingController _present = TextEditingController();
  final TextEditingController _next = TextEditingController();
  String? _refused;
  bool _busy = false;

  @override
  void dispose() {
    _present.dispose();
    _next.dispose();
    super.dispose();
  }

  Future<void> _save() async {
    if (_busy) return;
    setState(() {
      _busy = true;
      _refused = null;
    });
    try {
      await widget.api.send(
        'PUT',
        '/api/v1/account/password',
        body: {'password': _present.text, 'new_password': _next.text},
      );
      if (mounted) Navigator.of(context).pop(true);
    } on ApiRefusal catch (e) {
      if (mounted) {
        setState(() {
          _busy = false;
          _refused = e.message;
        });
      }
    }
  }

  /// The refusal, where the node named [field].
  String? _at(String field) => switch (_refused) {
    final why? when why.startsWith('`$field`: ') => why.substring(field.length + 4),
    _ => null,
  };

  @override
  Widget build(BuildContext context) {
    final refused = _refused;
    final elsewhere = refused != null && _at('password') == null && _at('new_password') == null;
    return ShellDialog(
      title: strings.changePassword,
      body: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          TextField(
            key: const ValueKey('present-password'),
            controller: _present,
            autofocus: true,
            obscureText: true,
            autofillHints: const [AutofillHints.password],
            decoration: InputDecoration(labelText: strings.presentPassword, errorText: _at('password')),
            onSubmitted: (_) => _save(),
          ),
          const SizedBox(height: 12),
          TextField(
            key: const ValueKey('next-password'),
            controller: _next,
            obscureText: true,
            autofillHints: const [AutofillHints.newPassword],
            decoration: InputDecoration(labelText: strings.newPassword, errorText: _at('new_password')),
            onSubmitted: (_) => _save(),
          ),
          if (elsewhere) ...[
            const SizedBox(height: 12),
            Text(refused, style: TextStyle(color: Theme.of(context).colorScheme.error)),
          ],
        ],
      ),
      actions: [
        TextButton(onPressed: () => Navigator.of(context).pop(), child: Text(strings.cancel)),
        FilledButton(key: const ValueKey('password-save'), onPressed: _busy ? null : _save, child: Text(strings.save)),
      ],
    );
  }
}
