# caney_forms

Use `package:caney_forms/caney_forms.dart`. It draws a guatiao `FormModel` in
a caney app. The model owns the schema, the draft, the rules and the secrets.

```dart
CaneyForm(model: draft, onSave: save)
```

Put the widget in a scrollable. Give `onSave` to show Save and guard Back
and Escape on an editor route pushed over another page. Omit it for an app
that keeps edits as they happen.
The app owns the draft and disposes it after editing.

```dart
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
});

typedef FormSave = FutureOr<Map<String, String>> Function(FormModel model);
typedef ProposePath = String? Function(String path, Map<String, Object?> draft);
```

`CaneyForm` takes the same named arguments, without `title`.

The schema as a whole is a record, with `properties`. A map, a variant without
`properties` or a list goes in one of its fields: `FormModel` throws an
`ArgumentError` for it otherwise.

- Start a dialog with a fresh draft. Its result is true after a save or null
  when closed. The result comes when the route has left, so the caller can
  dispose the draft then. Save first commits unfinished add boxes and checks
  the form. With stored secret placeholders, pass the placeholder to the host
  and also when reading the model in your save function. In a dialog, Enter in
  a one-line field saves; in a page, or in a group's own dialog
  (`widget: dialog`), it does not. While a save is not answered, nothing of
  the form takes a press or a key.
- A save reads the draft and returns an empty map on success or paths to
  messages on refusal. Use paths in guatiao's syntax, and the empty path for a
  message about the whole form. If a reason names a field in prose,
  `model.fieldNamedIn(reason)` can identify the path. Refusals are shown
  whatever happened to the draft meanwhile; what `onSave` itself changes in
  the draft counts as saved. Read the draft before the first `await`: a
  person who leaves during a save hands it back to the caller. A refusal that
  comes after the form has gone is a notice of the `ShellNotices` that was in
  scope, else a report to `FlutterError.reportError` without its words.
- The form goes to the first field it can show, in the map's order. A message
  about the whole form, or one for a path with no control (on the nearest
  field above it, else at the top), is said by guatiao's view; where no field
  takes the focus, the form scrolls to its top. A message goes once the person
  changes what it was about, so the whole form's goes at any change.
- Whatever `onSave` throws, an `Error` too, ends the saving, shows
  `form.saveRefused` and goes to `FlutterError.reportError` as thrown: keep
  what was typed, and secrets, out of its message.
- After a save a dialog closes. A page says `form.saved` once: as a notice of
  the `ShellNotices` in scope, else to a screen reader alone.
- A draft that differs from what it began with, or has an add box with text
  that would be added, asks before it is left, by caney's `confirmRemoval`: on
  Back and Escape, and on closing its window
  (`CloseGuard`, in any window). A dialog also asks on Close, outside press
  and sheet dismissal. The question takes the focus, and guatiao's add box adds
  its entry as the focus leaves it, so Keep editing shows the entry added.
  The app owns any navigation that replaces the editor without asking its
  route to pop.
- While a save is not answered, the same ways out ask whether to leave all the
  same (`form.stillSavingTitle`). The question goes once the save answers.
- One question serves every form of a page, and of a window that closes: about
  a save not answered where one runs, else about the changes. Where that save
  answers as the question stands and another form has changes, the person stays.
  Any other `PopScope` of the route is still asked. On the app's first route
  Back is the system's and is not held.
- The model says what changed, so a form built again still asks, and a
  changed form in a lazy list is kept alive. A change taken back is none, nor
  is what the app redraws (`partsChanged`). After a save the form calls
  `model.settle()`; call `model.settle(path)` for a value the app puts in.
- Fields follow `LookTokens`, including density and the control radius.
  They use guatiao's layout, controls, and screen reader labels.
  With `Steering.arrows`, focus starts on a control and text waits for OK.
  A dialog keeps its actions in view. In a page the actions follow the fields.
- Form words come from `AppWords`, with English and Spanish under the app's
  own `form.*` keys. Schema titles and help can be given through the model's
  `FormWords` metadata methods. The host sets the model's words after a
  frame. It keeps the draft, opened sections and focus across a language
  change. Use a model with one view at a time.
- Where `pickersGivePaths` is true (Windows, macOS, Linux), `file-path` has
  the window's file chooser, `folder-path` its folder chooser, and
  `new-file-path` asks by `pickExistingOrNewFile`, in the words of the
  `ShellWordsScope`. A refusal says so at the field. Cancellation stays quiet.
  A path chosen after the field's own text changed, or after a save began, is
  dropped.
- Android, iOS and the browser have no system chooser that gives a path to
  keep (a file's is a copy in the app's cache, and access to a folder is not
  kept); `localPathPickers: false` says the same of paths on another computer.
  There the form's own button offers what there is, and a path field with
  nothing to offer says that the path has to be typed. Typing stays available
  everywhere.
- `folders` are the app's own: a `folder-path` lists them in a dialog, on every
  system. A `new-file-path` with a proposal, where there is no system chooser,
  takes the proposal's name in one of them, asked for where there are several.
- `proposePath` answers the path the app proposes for the field at `path`, from
  the draft as it is. Null for none. It is called after a frame and at Save,
  not while building. One that throws goes to `FlutterError.reportError` and
  proposes nothing.
  - The draft it gets has no secret: not what the schema or the form marks as
    one, nor a held path, so it needs no placeholder. A value the form cannot
    see into is left out whole: a `$ref`, an object with neither `properties`
    nor a typed `additionalProperties`, a variant of an unknown arm, a list of
    lists or of variants, a value with no declared type, and every key the
    schema does not declare. A part that will replace a field declared plainly
    (a value, or a list or map of values) cannot be told from it until ready.
  - Which fields may follow is decided when a field is first seen: by the
    draft the form opens with, or as a list entry, a map entry or a variant's
    arm comes. A required field that is empty then may; it begins with the
    proposal, which is no change. One that holds something, or is not
    required, is not written.
  - It follows until something else writes it: the person, by typing or a
    chooser or a list, even to the same path; or the app. It is asked again
    after each change of the draft, drawn or not, and written only when the
    answer differs, never while the field has the focus. Save brings every
    following field up to date before it reads the draft. After a save
    nothing follows.
  - Where the field's button puts the proposal as it is, it follows from then,
    as a change of the person's. What the person gets through `folders`, a
    single one too, is their choice and does not follow. A save dialog suggests
    the proposal's name.
  - A field of a group that is not there yet is written once it is drawn or
    the group is there.
  - With `choicesFor`, a field is written only once it has been drawn, as only
    then is it known to take no choice.
  - In a list or map entry the draft did not open with, the proposal is part
    of the new entry, and counts as a change with it.
  - `proposeAgain` tells that something outside the draft changed, such as the
    app's own name field.
- Copy and cut from guatiao's secret controls use caney's `copySecret`,
  the same rule as `SecretField`. A system that refuses a private copy
  keeps the text in the field and says so through `ShellNotices` when one
  is in scope, else under the field, until a copy from it is taken. The
  platform caveats of guatiao's copy hook and caney's secret clipboard apply.
- A record can choose between a literal secret and a reference using
  guatiao's tagged `oneOf` with `x-variant-tag`. Mark the literal arm's
  member `x-sensitive` and describe the reference in its own arm. For
  example, a reference member can have `format: folder-path`. The app
  interprets the reference. A scalar secret string has no way to describe a
  separate provider and reference with the literal masked. That would
  need a schema and renderer contract in guatiao.

Use the same caney git URL and commit for both packages. For the full
dependency example and guatiao's loading requirements, see the README.
The form gallery is in `tool/gallery/forms`.
