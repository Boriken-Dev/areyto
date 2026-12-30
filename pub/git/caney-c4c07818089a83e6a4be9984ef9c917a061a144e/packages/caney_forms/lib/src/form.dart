import 'dart:async';

import 'package:caney/appearance.dart';
import 'package:caney/secret.dart' as secrets;
import 'package:caney/shell.dart';
import 'package:caney/windows.dart';
import 'package:flutter/foundation.dart';
import 'package:flutter/semantics.dart';
import 'package:guatiao_flutter/guatiao_flutter.dart';
import 'package:material_ui/material_ui.dart';

import 'paths.dart';
import 'proposals.dart';
import 'words.dart';

/// Saves a checked draft. Return an empty map on success, field paths for
/// refusals, and the empty path for a message about the whole form.
typedef FormSave = FutureOr<Map<String, String>> Function(FormModel model);

/// A form in the app's theme and language. Place it in a scrollable, on the
/// route that should handle Back and Escape.
class CaneyForm extends StatefulWidget {
  const CaneyForm({
    super.key,
    required this.model,
    this.onSave,
    this.placeholder,
    this.folders = const [],
    this.localPathPickers = true,
    this.choicesFor,
    this.proposePath,
    this.proposeAgain,
  });

  /// The caller owns this draft and disposes it after the view leaves.
  final FormModel model;

  /// Show Save and guard route dismissal. Omit for an app that keeps edits
  /// as they are made.
  final FormSave? onSave;

  /// A stored value that stands for a held secret, if the server uses one.
  final String? placeholder;

  /// Folders the app offers instead of a system folder chooser.
  final List<String> folders;

  /// Turn off system path choosers for forms about another computer.
  final bool localPathPickers;

  /// Choices supplied by the app for a field.
  final ChoicesFor? choicesFor;

  /// The path the app proposes for a path field.
  final ProposePath? proposePath;

  /// Tells that what [proposePath] goes by has changed outside the draft.
  final Listenable? proposeAgain;

  @override
  State<CaneyForm> createState() => _CaneyFormState();
}

/// Edits [model] in a shell dialog. Completes with true after saving and null
/// on dismissal. The caller owns the draft. Use a fresh draft for each opening.
Future<bool?> showCaneyFormDialog(
  BuildContext context, {
  required String title,
  required FormModel model,
  required FormSave onSave,
  String? placeholder,
  List<String> folders = const [],
  bool localPathPickers = true,
  ChoicesFor? choicesFor,
  ProposePath? proposePath,
  Listenable? proposeAgain,
}) async {
  final form = GlobalKey<_CaneyFormState>();
  Future<Object?>? left;
  final saved = await showShellDialog<bool>(
    context,
    selectableText: false,
    dismissible: (_) {
      unawaited(form.currentState?._leave());
      return false;
    },
    builder: (context) {
      left ??= ModalRoute.of(context)?.completed;
      return _InDialog(
        title: title,
        child: CaneyForm(
          key: form,
          model: model,
          onSave: onSave,
          placeholder: placeholder,
          folders: folders,
          localPathPickers: localPathPickers,
          choicesFor: choicesFor,
          proposePath: proposePath,
          proposeAgain: proposeAgain,
        ),
      );
    },
  );
  // The caller may dispose its draft as soon as this returns.
  await left;
  return saved;
}

/// The title of the dialog a form stands in.
class _InDialog extends InheritedWidget {
  const _InDialog({required this.title, required super.child});

  final String title;

  @override
  bool updateShouldNotify(_InDialog old) => title != old.title;
}

class _CaneyFormState extends State<CaneyForm>
    with AutomaticKeepAliveClientMixin
    implements PopEntry<Object?> {
  static final _built = <_CaneyFormState>{};

  final _focus = FormFocusController();
  final _top = GlobalKey();
  final _pathFields = <PathFieldState>{};
  // The path fields a system chooser gave nothing for, with what each held.
  final _noPath = <String, String?>{};
  // By path: what the app proposes, and what has to be typed.
  Map<String, String> _offered = const {};
  Set<String> _toType = const {};
  bool _lookQueued = false;
  late final _canPop = _CanPop(() => _blocksLeaving);
  ModalRoute<Object?>? _route;
  AppWords? _spoken;
  bool _worded = false;
  bool _wordsQueued = false;
  bool _saving = false;
  bool _asking = false;
  bool _letGo = false;
  bool _picking = false;
  // The question about a save that runs, while it stands.
  ModalRoute<Object?>? _question;
  int? _view;
  // The refusals of one judgement: one map until the next, as guatiao's view
  // takes another instance for another judgement. Never written into.
  Map<String, String> _problems = const {};

  /// Changes nobody saved, an entry not added yet, or a save not answered.
  bool get _toLose =>
      widget.onSave != null &&
      (_saving ||
          widget.model.isChanged ||
          widget.model.pendingEntries.isNotEmpty);

  String? get _title =>
      context.getInheritedWidgetOfExactType<_InDialog>()?.title;

  // One of [forms] asks for all of them: one whose save runs, if any, as its
  // answer takes that question away.
  static _CaneyFormState? _asker(Iterable<_CaneyFormState> forms) {
    final toLose = forms.where((form) => form._toLose);
    return toLose.where((form) => form._saving).firstOrNull ??
        toLose.firstOrNull;
  }

  Iterable<_CaneyFormState> get _inWindow =>
      _built.where((form) => form._view == _view);

  bool get _asksForWindow => this == _asker(_inWindow);

  // The first route has nothing to go back to: Back is the system's there.
  bool get _blocksLeaving => _route?.isFirst == false && _toLose && !_letGo;

  @override
  bool get wantKeepAlive => _toLose;

  @override
  ValueListenable<bool> get canPopNotifier => _canPop;

  @override
  void onPopInvoked(bool didPop) {}

  @override
  void onPopInvokedWithResult(bool didPop, Object? result) {
    if (!didPop && _blocksLeaving) unawaited(_leave());
  }

  @override
  void initState() {
    super.initState();
    _built.add(this);
    // What may follow a proposal is decided by the draft as first seen.
    if (widget.proposePath != null) Proposals.of(widget.model);
    _queueLook();
    widget.model.addListener(_changed);
    widget.proposeAgain?.addListener(_queueLook);
    // Typing in an add box tells nobody, and it has to be kept from the moment
    // the focus moves on.
    FocusManager.instance.addListener(_stateChanged);
  }

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    // A dialog's route asks `showCaneyFormDialog` about each dismissal itself.
    _view = View.of(context).viewId;
    final route = _title == null ? ModalRoute.of(context) : null;
    if (route != _route) {
      _route?.unregisterPopEntry(this);
      _route = route?..registerPopEntry(this);
    }
    _queueWords();
  }

  @override
  void didUpdateWidget(CaneyForm oldWidget) {
    super.didUpdateWidget(oldWidget);
    if (!identical(oldWidget.model, widget.model)) {
      oldWidget.model.removeListener(_changed);
      widget.model.addListener(_changed);
      _queueLook();
      _saving = false;
      _problems = const {};
      _noPath.clear();
      _worded = false;
      _queueWords();
    }
    if (oldWidget.proposeAgain != widget.proposeAgain) {
      oldWidget.proposeAgain?.removeListener(_queueLook);
      widget.proposeAgain?.addListener(_queueLook);
      _queueLook();
    }
    if ((oldWidget.proposePath == null) != (widget.proposePath == null) ||
        oldWidget.localPathPickers != widget.localPathPickers ||
        !listEquals(oldWidget.folders, widget.folders)) {
      _queueLook();
    }
    // Before the build, which tells which fields have choices.
    if (widget.proposePath != null) Proposals.of(widget.model);
    _stateChanged();
  }

  @override
  void dispose() {
    widget.model.removeListener(_changed);
    widget.proposeAgain?.removeListener(_queueLook);
    FocusManager.instance.removeListener(_stateChanged);
    _built.remove(this);
    _route?.unregisterPopEntry(this);
    _canPop.dispose();
    super.dispose();
  }

  bool get _hosted {
    final words = widget.model.words;
    return words is HostedWords && identical(words.app, _spoken);
  }

  // The model tells its listeners of new words, so not while one is building.
  void _queueWords() {
    _spoken = context.words;
    _worded = _worded || _hosted;
    if (_wordsQueued) return;
    _wordsQueued = true;
    WidgetsBinding.instance.addPostFrameCallback((_) {
      _wordsQueued = false;
      if (!mounted) return;
      if (!_hosted) {
        final current = widget.model.words;
        widget.model.words = HostedWords(
          _spoken!,
          current is HostedWords ? current.schemaWords : current,
        );
      }
      if (!_worded) setState(() => _worded = true);
    });
  }

  void _stateChanged() {
    updateKeepAlive();
    _canPop.changed();
  }

  void _changed() {
    _stateChanged();
    _queueLook();
  }

  // After the frame: the app may tell during a build.
  void _queueLook() {
    if (_lookQueued) return;
    _lookQueued = true;
    WidgetsBinding.instance
      ..addPostFrameCallback((_) {
        _lookQueued = false;
        if (mounted) _look();
      })
      ..ensureVisualUpdate();
  }

  PathPickers _pickers(FormModel model) => PathPickers(
    folders: widget.folders,
    local: widget.localPathPickers,
    refused: (path) {
      if (!mounted || !identical(model, widget.model)) return;
      setState(() => _noPath[path] = model.text(path));
      _announce(formWords(context)('form.pickRefused'));
    },
  );

  /// Has the proposals brought up to date, and finds the fields that have to
  /// be typed. At a save the focus keeps no field from being written.
  void _look({bool atSave = false}) {
    final model = widget.model;
    final drawn = {
      for (final field in _pathFields)
        field.widget.slot.path: (
          required: field.widget.slot.required,
          focused: !atSave && field.node.hasFocus,
        ),
    };
    final proposals = widget.proposePath == null
        ? Proposals.maybe(model)
        : Proposals.of(model);
    // While a save runs nothing is written, and what was offered stays.
    final found = proposals?.look(
      _saving ? null : widget.proposePath,
      drawn,
      choosing: widget.choicesFor != null,
    );
    final offered = _saving ? _offered : found ?? const <String, String>{};
    final pickers = _pickers(model);
    final toType = {
      for (final PathField(:slot) in _pathFields.map((field) => field.widget))
        if (!pickers.offers(slot.widget, offered[slot.path])) slot.path,
    };
    if (mapEquals(offered, _offered) && setEquals(toType, _toType)) return;
    setState(() {
      _offered = offered;
      _toType = toType;
    });
  }

  /// Asks whether to drop the changes, or to leave a save not answered; that
  /// question goes by itself once the save answers.
  Future<bool> _ask(BuildContext context) async {
    final words = formWords(context);
    final saving = _saving;
    _asking = true;
    try {
      return await confirmRemoval(
        context,
        title: words(saving ? 'form.stillSavingTitle' : 'form.discardTitle'),
        content: saving
            ? Builder(
                builder: (context) {
                  _question = ModalRoute.of(context);
                  return Text(words('form.stillSavingBody'));
                },
              )
            : null,
        body: saving ? null : words('form.discardBody'),
        action: words(saving ? 'form.leave' : 'form.discard'),
        keep: words(saving ? 'form.keepWaiting' : 'form.keepEditing'),
      );
    } finally {
      _asking = false;
      _question = null;
    }
  }

  /// Whether the form's window may close.
  Future<bool> _mayClose(BuildContext context) async {
    if (_asking) return false;
    final saving = _saving;
    final leave = await _ask(context);
    // The save may have answered and taken its question away.
    return leave || saving && _asker(_inWindow) == null;
  }

  /// The person's way out, which asks before changes are lost.
  Future<void> _leave() async {
    final route = ModalRoute.of(context);
    if (_asking || route == null || !route.isCurrent) return;
    final model = widget.model;
    final navigator = Navigator.of(context);
    final dialog = _title != null;
    final forms = dialog
        ? [this]
        : [
            for (final form in _built)
              if (form._route == route) form,
          ];
    // One question for every form of the page.
    if (_asker(forms.where((form) => form.mounted)) case final asker?) {
      if (!await asker._ask(asker.context)) return;
      if (!mounted || !route.isCurrent) return;
      if (!identical(model, widget.model)) return;
    }
    if (dialog) return navigator.pop();
    // Whatever else guards the page is still asked.
    for (final form in forms) {
      form._letGo = true;
    }
    await navigator.maybePop();
    for (final form in forms) {
      form._letGo = false;
    }
  }

  Future<void> _save() async {
    if (_saving || _asking) return;
    final model = widget.model;
    final pending = model.commitPendingEntries();
    // What follows is brought up to date, drawn or not, before it is read.
    _look(atSave: true);
    final checked = model.check(placeholder: widget.placeholder);
    if (checked.isNotEmpty || pending.isNotEmpty) {
      final shown = {
        for (final MapEntry(:key, :value) in checked.entries)
          if (!pending.containsKey(key)) key: value,
      };
      final paths = [...shown.keys, ...pending.keys];
      setState(() => _problems = shown);
      await _show(paths);
      return;
    }

    setState(() {
      _saving = true;
      _problems = const {};
      _noPath.clear();
    });
    _stateChanged();
    // Taken now: the form may be gone when the answer comes.
    final notices = ShellNotices.maybeOf(context);
    final words = formWords(context);
    final route = ModalRoute.of(context);
    Map<String, String> problems;
    try {
      problems = Map.of(await widget.onSave!(model));
    } catch (error, stack) {
      FlutterError.reportError(
        FlutterErrorDetails(
          exception: error,
          stack: stack,
          library: 'caney_forms',
          context: ErrorDescription('while saving a form'),
        ),
      );
      problems = {'': words('form.saveRefused')};
    }
    if (_question case final question? when question.isActive) {
      question.navigator?.removeRoute(question, false);
    }
    // The app may have disposed the draft of a form that is gone. One on its
    // way out shows a refusal to nobody.
    if (!mounted ||
        !identical(model, widget.model) ||
        problems.isNotEmpty && route?.isActive == false) {
      if (problems.isNotEmpty) {
        _refusedUnseen(notices, problems[''] ?? words('form.saveRefused'));
      }
      return;
    }
    if (problems.isEmpty) {
      Proposals.maybe(model)?.saved();
      model.settle();
    }
    setState(() {
      _saving = false;
      _problems = problems;
    });
    _changed();
    if (problems.isNotEmpty) return _show(problems.keys);
    if (_title == null) return _saySaved();
    // The app may have put a page over the dialog while saving.
    if (route!.isCurrent) {
      Navigator.of(context).pop(true);
    } else if (route.isActive) {
      Navigator.of(context).removeRoute(route, true);
    }
  }

  /// A refusal nobody is there to see. The report leaves out its words, which
  /// may quote what was typed.
  void _refusedUnseen(ShellNotices? notices, String said) {
    if (notices != null) {
      notices.show(said, kind: NoticeKind.error);
      return;
    }
    FlutterError.reportError(
      FlutterErrorDetails(
        exception: StateError('A save was refused after its form had gone'),
        library: 'caney_forms',
      ),
    );
  }

  /// Goes to a refusal: the first field there is, else the top of the form,
  /// where the view says what has no field, the whole form's first.
  Future<void> _show(Iterable<String> paths) async {
    final shown = _problems;
    if (!paths.contains('')) {
      for (final path in paths) {
        if (await _focus.focusField(path)) return;
        if (!mounted || !identical(_problems, shown)) return;
      }
    }
    await WidgetsBinding.instance.endOfFrame;
    final top = _top.currentContext;
    if (top != null && top.mounted) await Scrollable.ensureVisible(top);
  }

  void _saySaved() {
    final said = formWords(context)('form.saved');
    if (ShellNotices.maybeOf(context) case final notices?) {
      notices.show(said, kind: NoticeKind.success, replace: true);
    } else {
      _announce(said);
    }
  }

  void _announce(String said) => unawaited(
    SemanticsService.sendAnnouncement(
      View.of(context),
      said,
      Directionality.of(context),
    ),
  );

  /// The form's own button for a path field, where no system chooser gives a
  /// path; null where the field has to be typed.
  Widget? _button(FormFieldSlot slot, PathPickers pickers) {
    final path = slot.path;
    final proposal = _offered[path];
    final folders = slot.widget == 'folder' && widget.folders.isNotEmpty;
    if (!folders && proposal == null) return null;
    final words = formWords(context);
    return IconButton(
      key: Key('form-pick-$path'),
      tooltip: words(
        folders
            ? 'form.chooseFolder'
            : slot.widget == 'new_file' && widget.folders.isNotEmpty
            ? 'form.chooseNewFile'
            : 'form.useProposed',
      ),
      onPressed: slot.enabled ? () => _take(slot, pickers, proposal) : null,
      icon: Icon(folders ? Icons.folder_open : Icons.auto_fix_high),
    );
  }

  /// What [ask] answers for [path], one chooser at a time; null for an answer
  /// that comes too late: after a save began, with other text in the field, or
  /// with the draft gone.
  Future<String?> _chosen(String path, Future<String?> Function() ask) async {
    if (_picking) return null;
    _picking = true;
    final model = widget.model;
    final before = model.text(path);
    try {
      final chosen = await ask();
      final late =
          !mounted ||
          _saving ||
          !identical(model, widget.model) ||
          model.text(path) != before;
      return late ? null : chosen;
    } finally {
      _picking = false;
    }
  }

  Future<void> _take(
    FormFieldSlot slot,
    PathPickers pickers,
    String? proposal,
  ) async {
    final model = widget.model;
    final path = slot.path;
    final asks = pickers.asks(slot.widget, proposal);
    final chosen = await _chosen(
      path,
      () => pickers.offered(context, slot.widget, proposal),
    );
    if (chosen == null) return;
    final proposals = Proposals.maybe(model);
    asks ? proposals?.chosen(path) : proposals?.taken(path, chosen);
    model.setValue(path, chosen);
  }

  Future<bool> _copySecret(BuildContext field, String text) async {
    final answer = await secrets.copySecret(field, () async => text);
    final copied = answer is secrets.SecretCopied;
    if (field.mounted) {
      final said = copied ? null : formWords(field)('form.copyRefused');
      final notices = ShellNotices.maybeOf(field);
      if (notices == null) {
        field.findAncestorStateOfType<_SecretRoomState>()?.say(said);
      } else if (said != null) {
        notices.show(said, kind: NoticeKind.error);
      }
    }
    return copied;
  }

  @override
  Widget build(BuildContext context) {
    super.build(context);
    final words = formWords(context);
    final model = widget.model;
    final pickers = _pickers(model);
    final view = Material(
      key: _top,
      type: MaterialType.transparency,
      child: IntakeFormView(
        key: ObjectKey(model),
        model: model,
        enabled: !_saving,
        choicesFor: widget.choicesFor,
        copySecret: _copySecret,
        problems: _problems,
        notes: {
          for (final path in _toType) path: words('form.typePath'),
          for (final MapEntry(:key, :value) in _noPath.entries)
            if (model.text(key) == value) key: words('form.pickRefused'),
        },
        focusController: _focus,
        // Not from a group's own dialog, which would stay over what is saved.
        onSubmitted: _title == null
            ? null
            : (_) {
                if (ModalRoute.of(context)?.isCurrent ?? false) {
                  unawaited(_save());
                }
              },
        onPickPath: pickers.system
            ? (path, field, kind) async {
                final chosen = await _chosen(
                  path,
                  () => pickers.pick(
                    context,
                    path,
                    kind,
                    name:
                        fileName(_offered[path]) ?? fileName(model.text(path)),
                  ),
                );
                if (chosen != null) Proposals.maybe(model)?.chosen(path);
                return chosen;
              }
            : null,
        fieldBuilder: (context, slot, standard) {
          if (slot.sensitive) return _SecretRoom(child: standard);
          if (!isPathField(slot, widget.choicesFor)) {
            if (takesPath(slot.widget, slot.schema)) {
              Proposals.maybe(model)?.offersChoices(slot.path);
            }
            return standard;
          }
          return PathField(
            slot: slot,
            shown: _pathFields,
            look: _queueLook,
            button: pickers.system ? null : _button(slot, pickers),
            child: standard,
          );
        },
      ),
    );
    // While a save runs nothing of the form takes a press or a key, so
    // nothing is written that the save did not read.
    final body = ExcludeFocus(
      excluding: _saving,
      child: AbsorbPointer(absorbing: _saving, child: view),
    );
    final save = FilledButton(
      onPressed: _saving ? null : _save,
      child: Text(words(_saving ? 'form.saving' : 'form.save')),
    );
    Widget content;
    if (_title case final title?) {
      content = ShellDialog(
        title: title,
        body: body,
        actions: [
          TextButton(onPressed: _leave, child: Text(words('form.close'))),
          save,
        ],
      );
    } else {
      content = FirstFocus(
        child: Column(
          crossAxisAlignment: CrossAxisAlignment.stretch,
          children: [
            body,
            if (widget.onSave != null)
              Padding(
                padding: EdgeInsets.only(top: LookTokens.of(context).gap),
                child: Align(
                  alignment: AlignmentDirectional.centerEnd,
                  child: save,
                ),
              ),
          ],
        ),
      );
      if (widget.onSave != null) content = EscapeLeaves(child: content);
    }
    return CloseGuard(
      holds: () => _asksForWindow,
      ask: _mayClose,
      // Not seen until the model has the person's words, a frame after the first.
      child: Visibility(
        visible: _worded,
        maintainState: true,
        maintainAnimation: true,
        maintainSize: true,
        maintainFocusability: true,
        child: content,
      ),
    );
  }
}

/// A field with a secret, with room under it to say that a copy was refused.
class _SecretRoom extends StatefulWidget {
  const _SecretRoom({required this.child});

  final Widget child;

  @override
  State<_SecretRoom> createState() => _SecretRoomState();
}

class _SecretRoomState extends State<_SecretRoom> {
  String? _said;

  void say(String? said) => setState(() => _said = said);

  @override
  Widget build(BuildContext context) => Column(
    mainAxisSize: MainAxisSize.min,
    crossAxisAlignment: CrossAxisAlignment.stretch,
    children: [
      widget.child,
      if (_said case final said?)
        Semantics(
          liveRegion: true,
          child: Text(
            said,
            style: TextStyle(color: Theme.of(context).colorScheme.error),
          ),
        ),
    ],
  );
}

/// Whether one form lets its route be popped, worked out when asked.
class _CanPop extends ChangeNotifier implements ValueListenable<bool> {
  _CanPop(this._blocks);

  final bool Function() _blocks;

  @override
  bool get value => !_blocks();

  void changed() => notifyListeners();
}
