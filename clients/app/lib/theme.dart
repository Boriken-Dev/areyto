import 'package:material_ui/material_ui.dart';

/// The one colour every other is derived from.
const Color seed = Color(0xFF14A3A0);

/// The app's look: dark, so pictures carry the screen and the chrome stays quiet. Every colour comes from [seed].
ThemeData mediaTheme() {
  final base = ColorScheme.fromSeed(
    seedColor: seed,
    brightness: Brightness.dark,
    dynamicSchemeVariant: DynamicSchemeVariant.tonalSpot,
  );
  // Deeper than the scheme's own surfaces, so artwork stands out; still the seed's hue.
  final scheme = base.copyWith(
    surface: Color.lerp(base.surfaceContainerLowest, Colors.black, 0.35),
    surfaceContainerLowest: Color.lerp(base.surfaceContainerLowest, Colors.black, 0.5),
  );
  final text = Typography.material2021(platform: TargetPlatform.android).white
      .apply(bodyColor: scheme.onSurface, displayColor: scheme.onSurface);
  return ThemeData(
    colorScheme: scheme,
    brightness: Brightness.dark,
    scaffoldBackgroundColor: scheme.surface,
    canvasColor: scheme.surface,
    textTheme: text.copyWith(
      headlineLarge: text.headlineLarge?.copyWith(fontWeight: FontWeight.w700, letterSpacing: -0.5),
      headlineMedium: text.headlineMedium?.copyWith(fontWeight: FontWeight.w700, letterSpacing: -0.25),
      titleLarge: text.titleLarge?.copyWith(fontWeight: FontWeight.w600),
    ),
    appBarTheme: AppBarTheme(
      backgroundColor: Colors.transparent,
      surfaceTintColor: Colors.transparent,
      foregroundColor: scheme.onSurface,
      elevation: 0,
      scrolledUnderElevation: 0,
    ),
    navigationBarTheme: NavigationBarThemeData(
      backgroundColor: scheme.surfaceContainerLowest.withValues(alpha: 0.94),
      indicatorColor: scheme.primaryContainer,
      surfaceTintColor: Colors.transparent,
      height: 64,
      labelBehavior: NavigationDestinationLabelBehavior.alwaysShow,
    ),
    navigationRailTheme: NavigationRailThemeData(
      backgroundColor: scheme.surfaceContainerLowest,
      indicatorColor: scheme.primaryContainer,
      selectedIconTheme: IconThemeData(color: scheme.onPrimaryContainer),
      unselectedIconTheme: IconThemeData(color: scheme.onSurfaceVariant),
      selectedLabelTextStyle: TextStyle(color: scheme.onSurface, fontWeight: FontWeight.w600),
      unselectedLabelTextStyle: TextStyle(color: scheme.onSurfaceVariant),
    ),
    bottomSheetTheme: BottomSheetThemeData(
      backgroundColor: scheme.surfaceContainer,
      surfaceTintColor: Colors.transparent,
      showDragHandle: true,
    ),
    chipTheme: ChipThemeData(
      backgroundColor: scheme.surfaceContainerHigh,
      selectedColor: scheme.primaryContainer,
      side: BorderSide.none,
      shape: const StadiumBorder(),
    ),
    filledButtonTheme: FilledButtonThemeData(
      style: FilledButton.styleFrom(
        minimumSize: const Size(48, 48),
        padding: const EdgeInsets.symmetric(horizontal: 22),
        textStyle: const TextStyle(fontWeight: FontWeight.w600, fontSize: 15),
      ),
    ),
    outlinedButtonTheme: OutlinedButtonThemeData(
      style: OutlinedButton.styleFrom(
        minimumSize: const Size(48, 48),
        foregroundColor: scheme.onSurface,
        side: BorderSide(color: scheme.outlineVariant),
      ),
    ),
    iconButtonTheme: IconButtonThemeData(style: IconButton.styleFrom(minimumSize: const Size(48, 48))),
    inputDecorationTheme: InputDecorationTheme(
      filled: true,
      fillColor: scheme.surfaceContainerHigh,
      border: OutlineInputBorder(borderRadius: BorderRadius.circular(28), borderSide: BorderSide.none),
    ),
    dividerTheme: DividerThemeData(color: scheme.outlineVariant.withValues(alpha: 0.4)),
    sliderTheme: SliderThemeData(
      activeTrackColor: scheme.primary,
      inactiveTrackColor: scheme.onSurface.withValues(alpha: 0.24),
      thumbColor: scheme.primary,
      overlayShape: SliderComponentShape.noOverlay,
    ),
  );
}

/// The scrim that keeps text legible over a picture: from clear at [from] to the page's own colour at [to].
LinearGradient scrim(
  ColorScheme scheme, {
  AlignmentGeometry from = Alignment.topCenter,
  AlignmentGeometry to = Alignment.bottomCenter,
  double start = 0.35,
}) => LinearGradient(
  begin: from,
  end: to,
  stops: [start, 1],
  colors: [scheme.surface.withValues(alpha: 0), scheme.surface],
);

/// A tint for a card with no picture, chosen by [key] so the same kind always gets the same one: near the seed's hue, at
/// the scheme's own lightness.
Color tintFor(ColorScheme scheme, String key) {
  final hsl = HSLColor.fromColor(scheme.primaryContainer);
  // A hash of the text itself, so a kind keeps its tint across runs and platforms.
  final turn = (key.codeUnits.fold<int>(7, (h, c) => (h * 31 + c) & 0x3fffffff) % 360).toDouble();
  // Within a third of the wheel round the seed, so every tint is of one family.
  return hsl.withHue((hsl.hue + turn % 120 - 60) % 360).withSaturation((hsl.saturation * 0.7).clamp(0, 1)).toColor();
}
