import 'package:caney_core/language_names.dart';
import 'package:material_ui/material_ui.dart';

import '../look/look_tokens.dart';
import '../shell/focus_ring.dart';
import '../shell/menu_back.dart';
import '../shell/segmented_choice.dart';
import '../shell/settings_rows.dart';
import '../shell/tool_button.dart';
import 'app_look.dart';
import 'appearance.dart';
import 'words.dart';

/// A look's name in [words]: the word `look.<id>.name`, else its label.
String _name(AppWords words, AppLook look) =>
    words.maybe('look.${look.id}.name') ?? look.label;

String? _line(AppWords words, AppLook look) => switch (look.description) {
  final key? => words.maybe(key),
  null => null,
};

const _modes = [
  (ThemeMode.system, 'appearance.system'),
  (ThemeMode.light, 'appearance.light'),
  (ThemeMode.dark, 'appearance.dark'),
];

/// The person's look, mode and language, as rows of a settings page. A choice shows at once.
class AppearanceSettings extends StatelessWidget {
  const AppearanceSettings({
    super.key,
    required this.appearance,
    this.children = const [],
  });

  final Appearance appearance;

  /// Rows of the app's own, after caney's.
  final List<Widget> children;

  @override
  Widget build(BuildContext context) => ListenableBuilder(
    listenable: appearance,
    builder: (context, _) {
      final words = AppWords.of(context);
      final muted = LookTokens.of(context).muted;
      Widget? locked(Object? by) => by == null
          ? null
          : Text(words('appearance.locked'), style: TextStyle(color: muted));
      final looks = appearance.looks;
      final languages = appearance.languages;
      return SettingsGroup(
        title: words('appearance.title'),
        children: [
          if (looks.length > 1)
            SettingsRow(
              title: words('appearance.look'),
              note: locked(appearance.lockedLook),
              controlEnabled: appearance.lockedLook == null,
              below: _Looks(appearance: appearance),
            ),
          SettingsRow(
            title: words('appearance.mode'),
            note: locked(appearance.lockedMode),
            controlSaysTitle: true,
            control: SegmentedChoice<ThemeMode>(
              label: words('appearance.mode'),
              options: [
                for (final (mode, key) in _modes)
                  SegmentOption(value: mode, label: words(key)),
              ],
              selected: appearance.mode,
              onChanged: appearance.lockedMode == null
                  ? (mode) => appearance.choose(mode: mode)
                  : null,
            ),
          ),
          if (languages.length > 1)
            SettingsRow(
              title: words('appearance.language'),
              controlSaysTitle: true,
              control: SegmentedChoice<String>(
                label: words('appearance.language'),
                options: [
                  SegmentOption(
                    value: '',
                    label: words('appearance.system'),
                    tooltip: words('appearance.systemLanguage'),
                  ),
                  for (final language in languages)
                    SegmentOption(
                      value: language,
                      label: words.ownNameOfLanguage(language),
                    ),
                ],
                selected: appearance.offered(appearance.choice.language) ?? '',
                onChanged: (language) => appearance.choose(language: language),
              ),
            ),
          ...children,
        ],
      );
    },
  );
}

/// The looks: tiles with a picture of both sides, or a menu where they would not fit beside each other.
class _Looks extends StatelessWidget {
  const _Looks({required this.appearance});

  final Appearance appearance;

  static const _tile = 148.0;

  // The words of a tile and of the menu are a control's labels: no text to select.
  @override
  Widget build(BuildContext context) => SelectionContainer.disabled(
    child: LayoutBuilder(
      builder: (context, room) {
        final scale = MediaQuery.textScalerOf(context).scale(1);
        return room.maxWidth < 2 * _tile * scale + 8
            ? _menu(context)
            : Wrap(
                spacing: 8,
                runSpacing: 8,
                children: [
                  for (final look in appearance.looks)
                    SizedBox(
                      width: _tile * scale,
                      child: _tiled(context, look),
                    ),
                ],
              );
      },
    ),
  );

  VoidCallback? _choosing(AppLook look) => appearance.lockedLook == null
      ? () => appearance.choose(look: look.id)
      : null;

  Widget _tiled(BuildContext context, AppLook look) {
    final tokens = LookTokens.of(context);
    final text = Theme.of(context).textTheme;
    final words = AppWords.of(context);
    final chosen = identical(look, appearance.look);
    final corner = BorderRadius.circular(tokens.radius);
    return MergeSemantics(
      child: Semantics(
        button: true,
        enabled: appearance.lockedLook == null,
        selected: chosen,
        child: FocusRing(
          radius: corner,
          child: Material(
            type: MaterialType.transparency,
            shape: RoundedRectangleBorder(
              borderRadius: corner,
              side: BorderSide(
                color: chosen ? tokens.accent : tokens.border,
                width: chosen ? 2 : 1,
              ),
            ),
            clipBehavior: Clip.antiAlias,
            child: InkWell(
              onTap: _choosing(look),
              child: Padding(
                padding: const EdgeInsets.all(8),
                child: Column(
                  crossAxisAlignment: CrossAxisAlignment.start,
                  mainAxisSize: MainAxisSize.min,
                  children: [
                    Row(
                      children: [
                        Expanded(
                          child: Text(
                            _name(words, look),
                            style: text.bodyMedium?.copyWith(
                              color: tokens.text,
                              fontWeight: chosen ? FontWeight.w700 : null,
                            ),
                          ),
                        ),
                        if (chosen)
                          Icon(Icons.check, size: 16, color: tokens.accent),
                      ],
                    ),
                    const SizedBox(height: 6),
                    ExcludeSemantics(child: _LookPicture(look: look)),
                    if (_line(words, look) case final line?) ...[
                      const SizedBox(height: 6),
                      Text(
                        line,
                        style: text.bodySmall?.copyWith(color: tokens.muted),
                      ),
                    ],
                  ],
                ),
              ),
            ),
          ),
        ),
      ),
    );
  }

  Widget _menu(BuildContext context) {
    final words = AppWords.of(context);
    final chosen = appearance.look;
    return BackMenuAnchor(
      menuChildren: [
        for (final look in appearance.looks)
          RadioMenuButton<String>(
            value: look.id,
            groupValue: chosen.id,
            onChanged: (_) => appearance.choose(look: look.id),
            child: Text(_name(words, look)),
          ),
      ],
      builder: (context, menu, _) => Align(
        alignment: AlignmentDirectional.centerStart,
        child: OutlinedButton(
          onPressed: appearance.lockedLook == null
              ? () => menu.isOpen ? menu.close() : menu.open()
              : null,
          child: Row(
            mainAxisSize: MainAxisSize.min,
            children: [
              Flexible(child: Text(_name(words, chosen))),
              const Icon(Icons.arrow_drop_down, size: 18),
            ],
          ),
        ),
      ),
    );
  }
}

/// A small picture of a look: its light side and its dark one, beside each other.
class _LookPicture extends StatelessWidget {
  const _LookPicture({required this.look});

  final AppLook look;

  @override
  Widget build(BuildContext context) => SizedBox(
    height: 44,
    width: double.infinity,
    child: CustomPaint(
      painter: _Picture(
        look.light.tokens,
        look.dark.tokens,
        LookTokens.of(context).border,
        Directionality.of(context),
      ),
    ),
  );
}

class _Picture extends CustomPainter {
  const _Picture(this.light, this.dark, this.border, this.direction);

  final LookTokens light, dark;
  final Color border;
  final TextDirection direction;

  @override
  void paint(Canvas canvas, Size size) {
    final half = size.width / 2;
    final sides = direction == TextDirection.ltr
        ? [light, dark]
        : [dark, light];
    for (final (index, side) in sides.indexed) {
      final box = Rect.fromLTWH(index * half, 0, half, size.height);
      final paint = Paint()..color = side.bg;
      canvas.drawRect(box, paint);
      final card = Rect.fromLTRB(
        box.left + 6,
        box.top + 7,
        box.right - 6,
        box.bottom,
      );
      final corner = Radius.circular(side.radius.clamp(0, 8).toDouble());
      canvas.drawRRect(
        RRect.fromRectAndCorners(card, topLeft: corner, topRight: corner),
        paint..color = side.surface,
      );
      void bar(double top, double width, double height, Color colour) {
        canvas.drawRRect(
          RRect.fromRectAndRadius(
            Rect.fromLTWH(card.left + 6, card.top + top, width, height),
            Radius.circular(side.controlRadius.clamp(0, height / 2).toDouble()),
          ),
          paint..color = colour,
        );
      }

      final wide = card.width - 12;
      bar(6, wide * 0.8, 4, side.text);
      bar(14, wide * 0.55, 4, side.muted);
      bar(23, wide * 0.45, 9, side.accent);
    }
    canvas.drawRect(
      (Offset.zero & size).deflate(0.5),
      Paint()
        ..style = PaintingStyle.stroke
        ..color = border,
    );
  }

  @override
  bool shouldRepaint(_Picture old) =>
      old.light != light ||
      old.dark != dark ||
      old.border != border ||
      old.direction != direction;
}

/// A button for a bar, which opens the look, the mode and the language as a menu.
class AppearanceButton extends StatelessWidget {
  const AppearanceButton({super.key, required this.appearance});

  final Appearance appearance;

  @override
  Widget build(BuildContext context) {
    final words = AppWords.of(context);
    return ToolMenu(
      icon: Icons.palette_outlined,
      tooltip: words('appearance.title'),
      items: () => _items(words),
    );
  }

  List<ShellMenuItem> _items(AppWords words) {
    ShellMenuItem entry(
      String kind,
      String label, {
      required bool chosen,
      required VoidCallback? onPressed,
    }) => ShellMenuItem(
      label: label,
      checked: chosen,
      semanticsLabel: '${words(kind)}: $label',
      onPressed: onPressed,
    );
    final looks = appearance.looks;
    final languages = appearance.languages;
    final language = appearance.offered(appearance.choice.language) ?? '';
    return [
      if (looks.length > 1) ...[
        for (final look in looks)
          entry(
            'appearance.look',
            _name(words, look),
            chosen: identical(look, appearance.look),
            onPressed: appearance.lockedLook == null
                ? () => appearance.choose(look: look.id)
                : null,
          ),
        const ShellMenuItem.divider(),
      ],
      for (final (mode, key) in _modes)
        entry(
          'appearance.mode',
          words(key),
          chosen: appearance.mode == mode,
          onPressed: appearance.lockedMode == null
              ? () => appearance.choose(mode: mode)
              : null,
        ),
      if (languages.length > 1) ...[
        const ShellMenuItem.divider(),
        entry(
          'appearance.language',
          words('appearance.systemLanguage'),
          chosen: language.isEmpty,
          onPressed: () => appearance.choose(language: ''),
        ),
        for (final each in languages)
          entry(
            'appearance.language',
            words.ownNameOfLanguage(each),
            chosen: language == each,
            onPressed: () => appearance.choose(language: each),
          ),
      ],
    ];
  }
}
