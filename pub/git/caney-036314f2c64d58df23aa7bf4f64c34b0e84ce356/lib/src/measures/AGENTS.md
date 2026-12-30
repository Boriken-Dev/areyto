# Ages, spans, sizes and counts in words

`package:caney/measures.dart` (also in `caney.dart`). It has the reckoning and the words of `package:caney_core/measures.dart`
(`clockText`, and `ago`, `span`, `dayTime`, `byteSize`, `compactCount` on `AppWords`: `packages/caney_core/AGENTS.md`), and texts
that count on.

```dart
CountingText(String Function(DateTime now) text, {bool counting = true, String Function(DateTime now)? tooltip,
    String Function(DateTime now)? semanticsLabel, TextStyle? style, TextAlign? textAlign, int? maxLines,
    TextOverflow? overflow, bool? softWrap});
AgeText(DateTime then, {Duration justNow = const Duration(minutes: 1), bool exact = true,
    TextStyle? style, TextAlign? textAlign, int? maxLines, TextOverflow? overflow, bool? softWrap});
ElapsedText(DateTime since, {DateTime? until, bool asClock = false, int units = 2,
    TextStyle? style, TextAlign? textAlign, int? maxLines, TextOverflow? overflow, bool? softWrap});
```

```dart
AgeText(run.finished)                              // 3 min ago; the day and time in a tooltip
ElapsedText(run.started, until: run.finished)      // 1 h 20 min, counting while `finished` is null
ElapsedText(track.started, asClock: true)          // 1:02:03
CountingText((now) => 'Closes in ${AppWords.of(context).span(closing.difference(now))}')
```

- **One timer, a second long, for all of them**, and none while nothing counts: a text with `counting` false, one that
  `TickerMode` hides (a page covered by another, a section not shown) and every one while the app has no window on the screen.
  Shown again, they say the time at once.
- A text is drawn again only when its words, tooltip or label changed. One whose words throw is reported to
  `FlutterError`, and the others count on.
- The time is the `clock` package's, so a widget test's `pump(duration)` moves it.
- `AgeText` with `exact` puts `dayTime` in a tooltip and after the age for a screen reader. A change is not announced.
- `ElapsedText`: a time not begun is nothing (`0 s`, `0:00`); `until` makes it stand still; a clock has figures of one width.
- `find.byTooltip` of `flutter_test` does not find the tooltip: look for a `material_ui` `Tooltip` by its `message`.
