// The people: each account with its groups and where it comes from, one account's page, and the rights by group and by
// person.

import 'package:caney/shell.dart'
    show
        EmptyState,
        ListDetail,
        SegmentOption,
        SegmentedChoice,
        SettingsGroup,
        SettingsRow,
        confirmAction,
        confirmRemoval,
        showShellDialog,
        ShellDialog;
import 'package:caney/window_files.dart' show copyText;
import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../strings.dart';
import 'node.dart';

/// Groups as a person types them, apart by commas or spaces.
List<String> groupsOf(String typed) => typed.split(RegExp(r'[,\s]+')).where((g) => g.isNotEmpty).toSet().toList();

class PeopleSettings extends StatefulWidget {
  const PeopleSettings({super.key, required this.node, required this.chosen, required this.onChoose});

  final SettingsNode node;

  /// The account whose page is shown, by name.
  final String? chosen;
  final ValueChanged<String?> onChoose;

  @override
  State<PeopleSettings> createState() => _PeopleSettingsState();
}

class _PeopleSettingsState extends State<PeopleSettings> {
  List<NodeAccount>? _accounts;
  NodeGrants _grants = const NodeGrants();
  String? _failed;

  SettingsNode get _node => widget.node;

  @override
  void initState() {
    super.initState();
    _read();
  }

  Future<void> _read() async {
    try {
      final accounts = await _node.accounts();
      final grants = await _node.grants();
      if (!mounted) return;
      setState(() {
        _failed = null;
        _accounts = accounts;
        _grants = grants;
      });
    } on ApiRefusal catch (e) {
      if (mounted && !e.unauthorized) setState(() => _failed = e.message);
    }
  }

  void _say(String words) => ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(words)));

  /// Does [change] and reads again; a refusal is said as the node worded it.
  Future<bool> _do(Future<void> Function() change) async {
    var done = true;
    try {
      await change();
    } on ApiRefusal catch (e) {
      done = false;
      if (mounted && !e.unauthorized) _say(e.message);
    }
    if (mounted) await _read();
    return done;
  }

  Future<void> _showKey(String key) => showShellDialog<void>(
    context,
    builder: (dialog) => ShellDialog(
      title: strings.keyMade,
      body: Column(
        crossAxisAlignment: CrossAxisAlignment.start,
        mainAxisSize: MainAxisSize.min,
        children: [
          Text(strings.keyShownOnce),
          const SizedBox(height: 12),
          SelectableText(key, key: const ValueKey('new-key')),
        ],
      ),
      actions: [
        TextButton(onPressed: () => copyText(dialog, key), child: Text(strings.copy)),
        FilledButton(
          key: const ValueKey('key-done'),
          onPressed: () => Navigator.of(dialog).pop(),
          child: Text(strings.done),
        ),
      ],
    ),
  );

  Future<void> _add() async {
    final made = await showShellDialog<NewAccount>(context, builder: (_) => _AccountDialog(node: _node));
    if (made == null || !mounted) return;
    await _read();
    if (made.key case final key? when mounted) await _showKey(key);
    if (mounted) widget.onChoose(made.name);
  }

  Widget _list(List<NodeAccount> accounts) => ListView(
    children: [
      Padding(
        padding: const EdgeInsets.fromLTRB(16, 12, 16, 8),
        child: Align(
          alignment: AlignmentDirectional.centerStart,
          child: FilledButton.icon(
            key: const ValueKey('add-account'),
            onPressed: _add,
            icon: const Icon(Icons.person_add_alt),
            label: Text(strings.addAccount),
          ),
        ),
      ),
      for (final account in accounts)
        ListTile(
          key: ValueKey('account-${account.name}'),
          title: Text(account.name),
          subtitle: Text(
            [
              strings.accountKind(account.kind),
              if (account.groups.isNotEmpty) account.groups.join(', '),
              if (account.disabled) strings.accountOff,
              ?account.unreadable,
            ].join(' · '),
          ),
          selected: account.name == widget.chosen,
          onTap: () => widget.onChoose(account.name),
        ),
      Padding(
        padding: const EdgeInsets.all(16),
        child: _RightsGroup(grants: _grants, onEdit: _editGrant, onRemove: _removeGrant),
      ),
    ],
  );

  Future<void> _editGrant(NodeGrant? grant) async {
    final changed = await showShellDialog<bool>(
      context,
      builder: (_) => _GrantDialog(node: _node, grants: _grants, grant: grant),
    );
    if (changed == true && mounted) await _read();
  }

  Future<void> _removeGrant(NodeGrant grant) async {
    final who = strings.subject(grant.subject);
    if (!await confirmRemoval(context, title: strings.removeRightsAsk(who), action: strings.remove) || !mounted) {
      return;
    }
    await _do(() => _node.removeGrant(grant.subject));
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
    final accounts = _accounts;
    if (accounts == null) return Center(child: CircularProgressIndicator(semanticsLabel: strings.loading));
    final chosen = accounts.where((a) => a.name == widget.chosen).firstOrNull;
    return ListDetail(
      list: _list(accounts),
      detail: chosen == null ? null : _accountPage(chosen),
      onClose: () => widget.onChoose(null),
      empty: Center(child: Text(strings.chooseAccount)),
      size: 560,
      listMin: 260,
      detailMin: 380,
    );
  }

  Widget _accountPage(NodeAccount account) {
    final theme = Theme.of(context);
    final kept = account.kind == 'password' || account.kind == 'key';
    final name = account.name;
    return ListView(
      key: const ValueKey('account-page'),
      padding: const EdgeInsets.all(16),
      children: [
        Text(name, style: theme.textTheme.headlineSmall),
        Text(strings.accountKind(account.kind)),
        if (account.disabled) Text(strings.accountOff),
        if (account.unreadable case final why?) Text(why, style: TextStyle(color: theme.colorScheme.error)),
        const SizedBox(height: 16),
        SettingsGroup(
          children: [
            SettingsRow(
              title: strings.groups,
              description: account.groups.isEmpty ? strings.noGroups : account.groups.join(', '),
              control: kept
                  ? IconButton(
                      key: const ValueKey('change-groups'),
                      tooltip: strings.changeGroups,
                      icon: const Icon(Icons.edit_outlined),
                      onPressed: () => _changeGroups(account),
                    )
                  : null,
            ),
            if (account.kind == 'password')
              SettingsRow(
                title: strings.newPassword,
                control: IconButton(
                  key: const ValueKey('new-password'),
                  tooltip: strings.newPassword,
                  icon: const Icon(Icons.password),
                  onPressed: () => _newPassword(account),
                ),
              ),
            if (account.kind == 'key')
              SettingsRow(
                title: strings.newKey,
                control: IconButton(
                  key: const ValueKey('replace-key'),
                  tooltip: strings.newKey,
                  icon: const Icon(Icons.key),
                  onPressed: () => _newKey(account),
                ),
              ),
            SettingsRow(
              title: strings.endSignIns,
              control: IconButton(
                key: const ValueKey('end-sign-ins'),
                tooltip: strings.endSignIns,
                icon: const Icon(Icons.logout),
                onPressed: () => _endSignIns(account),
              ),
            ),
          ],
        ),
        if (kept) ...[
          const SizedBox(height: 16),
          Wrap(
            spacing: 8,
            runSpacing: 8,
            children: [
              OutlinedButton(
                key: const ValueKey('toggle-account'),
                onPressed: () => _do(() => _node.changeAccount(name, disabled: !account.disabled)),
                child: Text(account.disabled ? strings.turnOn : strings.turnOff),
              ),
              OutlinedButton.icon(
                key: const ValueKey('remove-account'),
                onPressed: () => _remove(account),
                icon: const Icon(Icons.delete_outline),
                label: Text(strings.removeAccount),
              ),
            ],
          ),
        ],
      ],
    );
  }

  Future<void> _changeGroups(NodeAccount account) async {
    final typed = await _ask(strings.changeGroups, strings.groupsHint, account.groups.join(', '));
    if (typed != null) await _do(() => _node.changeAccount(account.name, groups: groupsOf(typed)));
  }

  Future<void> _newPassword(NodeAccount account) async {
    final typed = await _ask(strings.newPassword, strings.password, '', secret: true);
    if (typed == null || typed.isEmpty) return;
    if (await _do(() => _node.changeAccount(account.name, password: typed)) && mounted) {
      _say(strings.passwordChanged);
    }
  }

  Future<void> _newKey(NodeAccount account) async {
    if (!await confirmAction(context, title: strings.newKeyAsk, action: strings.newKey) || !mounted) return;
    String? key;
    await _do(() async => key = await _node.rotateKey(account.name));
    if (key case final made? when mounted) await _showKey(made);
  }

  Future<void> _endSignIns(NodeAccount account) async {
    if (!await confirmAction(context, title: strings.endSignInsAsk(account.name), action: strings.endSignIns) ||
        !mounted) {
      return;
    }
    if (await _do(() => _node.endSignIns(account.name)) && mounted) _say(strings.signInsEnded);
  }

  Future<void> _remove(NodeAccount account) async {
    if (!await confirmRemoval(
          context,
          title: strings.removeAccountAsk(account.name),
          body: strings.removeAccountBody,
          action: strings.removeAccount,
        ) ||
        !mounted) {
      return;
    }
    if (await _do(() => _node.removeAccount(account.name)) && mounted) widget.onChoose(null);
  }

  /// One line asked of the person; `null` when they leave it.
  Future<String?> _ask(String title, String label, String start, {bool secret = false}) => showShellDialog<String>(
    context,
    builder: (_) => _LineDialog(title: title, label: label, start: start, secret: secret),
  );
}

class _LineDialog extends StatefulWidget {
  const _LineDialog({required this.title, required this.label, required this.start, required this.secret});

  final String title, label, start;
  final bool secret;

  @override
  State<_LineDialog> createState() => _LineDialogState();
}

class _LineDialogState extends State<_LineDialog> {
  late final TextEditingController _text = TextEditingController(text: widget.start);

  @override
  void dispose() {
    _text.dispose();
    super.dispose();
  }

  void _save() => Navigator.of(context).pop(_text.text);

  @override
  Widget build(BuildContext context) => ShellDialog(
    title: widget.title,
    body: TextField(
      key: const ValueKey('line'),
      controller: _text,
      autofocus: true,
      obscureText: widget.secret,
      decoration: InputDecoration(labelText: widget.label),
      onSubmitted: (_) => _save(),
    ),
    actions: [
      TextButton(onPressed: () => Navigator.of(context).pop(), child: Text(strings.cancel)),
      FilledButton(key: const ValueKey('line-save'), onPressed: _save, child: Text(strings.save)),
    ],
  );
}

/// An account made: its name, and its key where it has one.
class NewAccount {
  const NewAccount(this.name, this.key);

  final String name;
  final String? key;
}

class _AccountDialog extends StatefulWidget {
  const _AccountDialog({required this.node});

  final SettingsNode node;

  @override
  State<_AccountDialog> createState() => _AccountDialogState();
}

class _AccountDialogState extends State<_AccountDialog> {
  final TextEditingController _name = TextEditingController();
  final TextEditingController _password = TextEditingController();
  final TextEditingController _groups = TextEditingController();
  String _kind = 'password';
  String? _refused;
  bool _busy = false;

  @override
  void dispose() {
    _name.dispose();
    _password.dispose();
    _groups.dispose();
    super.dispose();
  }

  Future<void> _add() async {
    if (_busy) return;
    setState(() {
      _busy = true;
      _refused = null;
    });
    final name = _name.text.trim();
    try {
      final key = await widget.node.addAccount(
        name,
        kind: _kind,
        password: _kind == 'password' ? _password.text : null,
        groups: groupsOf(_groups.text),
      );
      if (mounted) Navigator.of(context).pop(NewAccount(name, key));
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
    final elsewhere = refused != null && _at('name') == null && _at('password') == null;
    return ShellDialog(
      title: strings.addAccount,
      body: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          TextField(
            key: const ValueKey('account-name'),
            controller: _name,
            autofocus: true,
            decoration: InputDecoration(labelText: strings.accountName, errorText: _at('name')),
            onSubmitted: (_) => _add(),
          ),
          const SizedBox(height: 12),
          SegmentedChoice<String>(
            label: strings.signsInWith,
            options: [
              SegmentOption(value: 'password', label: strings.password),
              SegmentOption(value: 'key', label: strings.keyWord),
            ],
            selected: _kind,
            onChanged: (kind) => setState(() => _kind = kind),
          ),
          if (_kind == 'password') ...[
            const SizedBox(height: 12),
            TextField(
              key: const ValueKey('account-password'),
              controller: _password,
              obscureText: true,
              decoration: InputDecoration(labelText: strings.password, errorText: _at('password')),
              onSubmitted: (_) => _add(),
            ),
          ],
          const SizedBox(height: 12),
          TextField(
            key: const ValueKey('account-groups'),
            controller: _groups,
            decoration: InputDecoration(labelText: strings.groups, helperText: strings.groupsHint),
            onSubmitted: (_) => _add(),
          ),
          if (elsewhere) ...[
            const SizedBox(height: 12),
            Text(refused, style: TextStyle(color: Theme.of(context).colorScheme.error)),
          ],
        ],
      ),
      actions: [
        TextButton(onPressed: () => Navigator.of(context).pop(), child: Text(strings.cancel)),
        FilledButton(key: const ValueKey('account-add'), onPressed: _busy ? null : _add, child: Text(strings.add)),
      ],
    );
  }
}

class _RightsGroup extends StatelessWidget {
  const _RightsGroup({required this.grants, required this.onEdit, required this.onRemove});

  final NodeGrants grants;
  final ValueChanged<NodeGrant?> onEdit;
  final ValueChanged<NodeGrant> onRemove;

  @override
  Widget build(BuildContext context) => SettingsGroup(
    title: strings.whoMayDoWhat,
    description: grants.configured ? strings.rightsInFile : null,
    children: [
      for (final grant in grants.grants)
        SettingsRow(
          key: ValueKey('grant-${grant.subject}'),
          title: strings.subject(grant.subject),
          description: grant.rights.join(', '),
          control: grants.configured
              ? null
              : Row(
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    IconButton(
                      key: ValueKey('change-grant-${grant.subject}'),
                      tooltip: strings.changeRights,
                      icon: const Icon(Icons.edit_outlined),
                      onPressed: () => onEdit(grant),
                    ),
                    IconButton(
                      key: ValueKey('remove-grant-${grant.subject}'),
                      tooltip: strings.remove,
                      icon: const Icon(Icons.delete_outline),
                      onPressed: () => onRemove(grant),
                    ),
                  ],
                ),
        ),
      if (!grants.configured)
        SettingsRow(
          title: strings.addRights,
          control: IconButton(
            key: const ValueKey('add-grant'),
            tooltip: strings.addRights,
            icon: const Icon(Icons.add),
            onPressed: () => onEdit(null),
          ),
        ),
    ],
  );
}

/// The rights of one group or person, ticked.
class _GrantDialog extends StatefulWidget {
  const _GrantDialog({required this.node, required this.grants, this.grant});

  final SettingsNode node;
  final NodeGrants grants;

  /// The grant changed; none for one added.
  final NodeGrant? grant;

  @override
  State<_GrantDialog> createState() => _GrantDialogState();
}

class _GrantDialogState extends State<_GrantDialog> {
  final TextEditingController _name = TextEditingController();
  String _for = 'group';
  late final Set<String> _rights = {...?widget.grant?.rights};
  String? _refused;

  @override
  void dispose() {
    _name.dispose();
    super.dispose();
  }

  String get _subject => widget.grant?.subject ?? (_for == 'any' ? 'any' : '$_for:${_name.text.trim()}');

  Future<void> _save() async {
    try {
      await widget.node.putGrant(_subject, _rights.toList());
      if (mounted) Navigator.of(context).pop(true);
    } on ApiRefusal catch (e) {
      if (mounted) setState(() => _refused = e.message);
    }
  }

  @override
  Widget build(BuildContext context) {
    // What the grant holds that is no right of its own, an alias say, is listed too, so that it stays ticked.
    final known = {for (final r in widget.grants.rights) r.name};
    final other = [...?widget.grant?.rights.where((r) => !known.contains(r))];
    return ShellDialog(
      title: widget.grant == null ? strings.addRights : strings.subject(widget.grant!.subject),
      body: Column(
        mainAxisSize: MainAxisSize.min,
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          if (widget.grant == null) ...[
            SegmentedChoice<String>(
              label: strings.rightsFor,
              options: [
                SegmentOption(value: 'group', label: strings.aGroup),
                SegmentOption(value: 'account', label: strings.aPerson),
                SegmentOption(value: 'any', label: strings.everyone),
              ],
              selected: _for,
              onChanged: (v) => setState(() => _for = v),
            ),
            if (_for != 'any') ...[
              const SizedBox(height: 12),
              TextField(
                key: const ValueKey('grant-name'),
                controller: _name,
                autofocus: true,
                decoration: InputDecoration(labelText: _for == 'group' ? strings.groupName : strings.accountName),
              ),
            ],
          ],
          for (final (name, about) in [
            for (final r in widget.grants.rights) (r.name, r.about),
            for (final r in other) (r, ''),
          ])
            CheckboxListTile(
              key: ValueKey('right-$name'),
              value: _rights.contains(name),
              title: Text(name),
              subtitle: about.isEmpty ? null : Text(about),
              onChanged: (on) => setState(() => on == true ? _rights.add(name) : _rights.remove(name)),
            ),
          if (_refused case final why?) Text(why, style: TextStyle(color: Theme.of(context).colorScheme.error)),
        ],
      ),
      actions: [
        TextButton(onPressed: () => Navigator.of(context).pop(), child: Text(strings.cancel)),
        FilledButton(key: const ValueKey('grant-save'), onPressed: _save, child: Text(strings.save)),
      ],
    );
  }
}
