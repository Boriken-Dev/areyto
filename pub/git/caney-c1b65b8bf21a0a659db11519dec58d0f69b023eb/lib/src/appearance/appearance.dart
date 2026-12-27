import 'package:caney_core/caney_core.dart'
    show AppBrand, WordPack, languageFallbacks, languageTag;
import 'package:material_ui/material_ui.dart';

import 'app_look.dart';
import 'caney_packs.dart';
import 'choice.dart';
import 'words.dart';

/// The brand, the looks offered, the words and the person's choice, told to what draws the app when any of them
/// changes.
class Appearance extends ChangeNotifier with WidgetsBindingObserver {
  /// The first of [looks] is the app's default. [words] is the app's pack; its languages are the ones offered, caney's
  /// where there is none. [onChanged] is told what the person chose, to keep.
  Appearance({
    required List<AppLook> looks,
    this.brand,
    WordPack? words,
    this._choice = const AppearanceChoice(),
    this.onChanged,
    this._lockedLook,
    this._lockedMode,
    this.fade = true,
  }) : _pack = words {
    _offer(looks);
    WidgetsFlutterBinding.ensureInitialized().addObserver(this);
  }

  final AppBrand? brand;
  final WordPack? _pack;
  final void Function(AppearanceChoice choice)? onChanged;

  /// False: a change of look or mode is at once, as it is with reduced motion and with a remote.
  final bool fade;

  AppearanceChoice _choice;
  String? _lockedLook;
  ThemeMode? _lockedMode;
  List<AppLook> _looks = const [];
  // Weakly, so that a look a server sends again is not kept once it is offered no more.
  final _branded = Expando<AppLook>();
  AppWords? _words;

  /// The looks offered, each with the brand's accent.
  List<AppLook> get looks => _looks;

  /// Other looks, as when a server's arrive; a chosen one among them takes the default's place.
  set looks(List<AppLook> looks) {
    _offer(looks);
    _changed();
  }

  void _offer(List<AppLook> looks) {
    if (looks.isEmpty) throw ArgumentError.value(looks, 'looks', 'none');
    final ids = <String>{};
    for (final look in looks) {
      // The second could never be chosen.
      if (!ids.add(look.id)) {
        throw ArgumentError.value(look.id, 'looks', 'two have this id');
      }
    }
    final brand = this.brand;
    _looks = List.unmodifiable([
      for (final look in looks)
        brand == null ? look : _branded[look] ??= look.branded(brand),
    ]);
  }

  /// What the person chose.
  AppearanceChoice get choice => _choice;

  /// A choice made elsewhere, as one read from a file or another window: [onChanged] is not told of it.
  set choice(AppearanceChoice choice) {
    if (choice == _choice) return;
    _choice = choice;
    _changed();
  }

  /// The person's choice, told to [onChanged]. What the organisation set is not changed.
  void choose({String? look, ThemeMode? mode, String? language}) {
    final next = _choice.copyWith(
      look: _lockedLook == null ? look : null,
      mode: _lockedMode == null ? mode : null,
      language: language,
    );
    if (next == _choice) return;
    choice = next;
    onChanged?.call(next);
  }

  /// The id of the look the organisation set, which the person sees and cannot change; null for none.
  String? get lockedLook => _lockedLook;

  set lockedLook(String? id) {
    if (id == _lockedLook) return;
    _lockedLook = id;
    _changed();
  }

  /// The mode the organisation set; null for none.
  ThemeMode? get lockedMode => _lockedMode;

  set lockedMode(ThemeMode? mode) {
    if (mode == _lockedMode) return;
    _lockedMode = mode;
    _changed();
  }

  /// The look in force: the organisation's, else the chosen one, else the first; an id nothing has reads as the first.
  AppLook get look {
    final id = _lockedLook ?? _choice.look;
    return _looks.firstWhere(
      (look) => look.id == id,
      orElse: () => _looks.first,
    );
  }

  ThemeMode get mode => _lockedMode ?? _choice.themeMode;

  /// The languages a person can choose.
  late final List<String> languages = List.unmodifiable(
    {
      if (_pack?.defaultLanguage case final language?
          when _pack!.languages.isNotEmpty)
        languageTag(language),
      ...(_pack == null || _pack.languages.isEmpty ? caneyWords : _pack)
          .languages,
    }.toList()..sort(),
  );

  String get _fallback => switch (_pack?.defaultLanguage) {
    final language? => languageTag(language),
    null => languages.contains('en') ? 'en' : languages.first,
  };

  /// The one of [languages] that [tag] falls back to, else one written in the script it reads; or null.
  String? offered(String tag) {
    for (final candidate in languageFallbacks(tag)) {
      if (languages.contains(candidate)) return candidate;
      // `zh-TW` is for who reads `zh-Hant` anywhere.
      if (!candidate.startsWith('zh-Han')) continue;
      for (final language in languages) {
        if (languageFallbacks(language).contains(candidate)) return language;
      }
    }
    return null;
  }

  // [tag] with its region, where its words are found by that; else the language offered for it.
  String? _read(String tag) {
    final found = offered(tag);
    if (found == null) return null;
    return languageFallbacks(tag).contains(found) ? languageTag(tag) : found;
  }

  /// The language in force: the chosen one where it is offered, else the system's first that is, each with its region;
  /// else the app's base one.
  String get language {
    final chosen = _choice.language;
    if (chosen.isNotEmpty) {
      if (_read(chosen) case final language?) return language;
    }
    for (final locale in WidgetsBinding.instance.platformDispatcher.locales) {
      if (_read(locale.toLanguageTag()) case final language?) return language;
    }
    return _fallback;
  }

  /// The words in force, for what has no context.
  AppWords get words {
    final language = this.language;
    final pack = look.words;
    final kept = _words;
    if (kept != null &&
        kept.language == language &&
        identical(kept.look, pack)) {
      return kept;
    }
    return _words = AppWords(language, look: pack, app: _pack, brand: brand);
  }

  void _changed() {
    _words = null;
    notifyListeners();
  }

  @override
  void didChangeLocales(List<Locale>? locales) => _changed();

  @override
  void dispose() {
    WidgetsBinding.instance.removeObserver(this);
    super.dispose();
  }
}
