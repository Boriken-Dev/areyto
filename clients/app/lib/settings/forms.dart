// A settings form over the schema the node answers: the module that checks it, the secrets the node keeps to itself,
// and where a refusal is said.

import 'package:flutter/foundation.dart' show kIsWeb;
import 'package:guatiao/guatiao.dart' show loadModule;
import 'package:guatiao_flutter/guatiao_flutter.dart';

import '../api/api.dart';
import 'node.dart';

/// What the node shows in place of a secret, and keeps the stored one for when it comes back.
const String hidden = '[redacted]';

Future<void>? _module;

/// Loads the module the forms are checked by: on the web, the one built beside the app; elsewhere it is linked in.
Future<void> formsReady() {
  if (!kIsWeb) return Future.value();
  return _module ??= loadModule(Uri.parse('guatiao_intake.wasm')).then(
    (_) {},
    onError: (Object e) {
      // Asked for again the next time.
      _module = null;
      throw e;
    },
  );
}

/// The paths of [value] that hold a secret the node did not show.
List<String> heldPaths(Object? value, [String at = '']) => switch (value) {
  hidden => [at],
  final Map<Object?, Object?> map => [
    for (final MapEntry(:key, value: inner) in map.entries) ...heldPaths(inner, at.isEmpty ? '$key' : '$at.$key'),
  ],
  final List<Object?> list => [for (var i = 0; i < list.length; i++) ...heldPaths(list[i], '$at[$i]')],
  _ => const [],
};

/// A draft of [answer]'s form holding [value], less the members named in [without], which the page sets itself.
FormModel draftOf(
  FormAnswer answer, {
  Object? value,
  Set<String> without = const {},
  FormWords words = const FormWords(),
}) {
  final schema = {...?answer.schema};
  Map<String, Object?>? form = answer.form;
  if (without.isNotEmpty) {
    if (schema['properties'] case final Map<Object?, Object?> properties) {
      schema['properties'] = {
        for (final MapEntry(:key, :value) in properties.entries)
          if (!without.contains(key)) '$key': value,
      };
    }
    if (schema['required'] case final List<Object?> required) {
      schema['required'] = [
        for (final name in required)
          if (!without.contains(name)) name,
      ];
    }
    // The form the schema implies, over what is left of it.
    form = null;
  }
  final held = heldPaths(value);
  return FormModel(
    schema: schema,
    form: form,
    value: {
      if (value case final Map<Object?, Object?> map)
        for (final MapEntry(:key, value: inner) in map.entries)
          if (!without.contains(key)) '$key': inner,
    },
    held: held,
    words: words,
  );
}

/// What a draft holds, its untouched secrets written as the node showed them.
Map<String, Object?> valueOf(FormModel draft) =>
    (draft.value(placeholder: hidden) as Map<Object?, Object?>).cast<String, Object?>();

/// The node's refusal, at the field it names, else over the form.
Map<String, String> refusedAt(FormModel draft, ApiRefusal refusal) {
  final path = draft.fieldNamedIn(refusal.message);
  if (path == null) return {'': refusal.message};
  // At its field, what is said before and with the field's name says nothing more.
  final said = '`${path.split('.').last}`: ';
  final at = refusal.message.indexOf(said);
  return {path: at < 0 ? refusal.message : refusal.message.substring(at + said.length)};
}
