# Markdown and code in colours

`package:caney/markdown.dart` reads a Markdown text (GitHub's), one from anywhere. `package:caney/code.dart` colours code. Neither is in `caney.dart`: an app that
does not import one carries none of it. The parser is `package:markdown`.

```dart
MarkdownView(text)                                        // in a column: as tall as its words
MarkdownView(text, scrolls: true, code: codeColours())    // a list of its own, code in colours
CustomScrollView(slivers: [SliverMarkdown(text)])         // inside a scroll view of the app's
```

## The widgets

```dart
class MarkdownView extends StatefulWidget {
  const MarkdownView(String text, {
    MarkdownLinkPress? onLink, bool Function(String address)? followsAlso,
    MarkdownPicture? picture, MarkdownCode? code, List<MarkdownWords> words = const [],
    bool lineBreaks = false, bool showHidden = true, bool copyCode = true, bool selectableText = true,
    bool scrolls = false, ScrollController? controller, EdgeInsetsGeometry padding = EdgeInsets.zero,
    MarkdownStyle? style,
  });
}
class SliverMarkdown extends StatefulWidget {             // the same, but no scrolls, controller or padding
  const SliverMarkdown(String text, {onLink, followsAlso, picture, code, words, lineBreaks, showHidden, copyCode, selectableText, style});
}
```

| Argument | What it does |
| --- | --- |
| `onLink` | Called for a pressed link that is offered (below). Null: the reader shows the address itself. |
| `followsAlso` | What else than `http`, `https` and `mailto` `onLink` is called for. |
| `picture` | Draws a picture. Null, or null answered: the picture's words, `Picture` where it has none. |
| `code` | Colours a code block: `codeColours()`, or the app's own. |
| `words` | The app's words that become links. |
| `lineBreaks` | A line break inside a paragraph stays one, rather than a space. |
| `showHidden` | Characters that are not seen are written `<U+XXXX>`. |
| `copyCode` | A code block has a button that copies it. |
| `selectableText` | False: no text of it is selected. |
| `scrolls` | `MarkdownView` is a list and builds only the blocks in view. |

`code`, `picture` and the `words` are kept from one build to the next: a new function or object at each build builds every block again.

`SliverMarkdown` is selected by an area above the scroll view: a caney page has one, elsewhere it is a `SelectableTextArea` (`lib/src/shell/TEXT.md`).

```dart
typedef MarkdownPicture = Widget? Function(BuildContext context, String address, String alt);
typedef MarkdownCode = TextSpan? Function(BuildContext context, String code, String? info, TextStyle style);   // null: plain
typedef MarkdownLinkPress = void Function(BuildContext context, String address, String label);

class MarkdownWords {
  const MarkdownWords({required RegExp pattern, required String? Function(Match match) address, bool asCode = false});
}

String plainMarkdown(String text, {bool showHidden = true});
```

`MarkdownWords`: with `asCode` the whole of an inline code span has to match, else any stretch of the text outside code and links; `address` answering null makes no
link. The address is the app's own: it goes to `onLink` as it is.

`plainMarkdown` gives the words a text shows, a block to a line and a table's cells by tab, with no marks of Markdown: for a notice, a copy, a reading aloud.

## A text from a stranger

- **Nothing is fetched.** A picture is its words unless `picture` draws it, and what that loads is the app's to judge.
- **Nothing opens without a person's press.** `onLink` is called in the click or key itself, with nothing awaited, so it may open a window or a link.
- `onLink` gets `http` and `https` with a host, `mailto` with no `//`, what `followsAlso` takes, and the addresses of `words`. An address with a space, a backslash, a control or a hidden
  character in it is not among them.
- **Never to `onLink`**, whatever `followsAlso` answers: `javascript:`, `vbscript:`, `data:`, `file:`; an address with a user name, or that is no address; `http` and
  `https` with no `//host`; a backslash, a control or a hidden character, percent-coded or not (the value of a mail's `body` may code line ends and tabs).
- **`followsAlso` is still asked about** every other address: a relative path (`..` in it too), `//host/path`, and any other scheme (`tel:`, one of an app's own). Its
  answer is the app's whole check of those.
- A press goes to the link that was under it, and a screen reader's action to the link its node stood for. Where the text changes so that the link is no longer there,
  it is dropped, and the focus goes to no link.
- Every other press, and every press with no `onLink`, is `openAddressText(context, address, mail: true)`: what it shows, copies and opens is in
  `lib/src/shell/ACTIONS.md`. The address in it is as it is sent, percent-encoded.
- The address is shown by a link while the pointer or the focus is on it, cut after 12 lines; the dialog has all of it. A link with no words shows its address.
  By touch, a link that is held shows the dialog, with an `onLink` or without: an app that opens a link at a tap shows the person nothing else first.
- HTML is the text it is, never drawn.
- With `showHidden`, what is not seen is written `<U+XXXX>` in words, code and addresses, as `showHidden` of `package:caney/text.dart` writes it
  (`packages/caney_core/AGENTS.md` has what that is and what stays).
- **Not drawn**: the title of a link or a picture, a link reference or a footnote that nothing refers to, the cells of a table's row past its header's, and what a fence says
  after its language (`code` is given it). Where a person approves a text, show them its source too.
- **Bounds**:
  - Quotes and lists are read 128 deep and indented 8 deep; a list's marker or task box is drawn at every depth. Where a marker would take more than half the width, or a
    marker or a quote's bar would leave words less than 8 times the letters' size, the marker stands above its item and the quote has no bar.
  - A table of more than 2,000 cells is lines of words with ` | ` between them, an `<address>` after a link's.
  - A block of the text itself (a paragraph, a whole list or quote) has 500 links to press, the app's `words` among them; those after are their words and `<address>`,
    the app's words only.
  - Link references put 100,000 characters of addresses and titles into one text, in its order; one that does not fit is left as written.
  - `codeColours` leaves code over `maxChars` plain. A text the parser cannot read is shown as it is.
- **A long list, quote or table** (more than 75 items, paragraphs or lines) is built in stretches, the first of 75 and then of 50: with `scrolls`, and as `SliverMarkdown`,
  only those in view. A table within a list or a quote counts as one for each 20 of its cells. What is in a stretch stays in it as the text grows.
  **Without `scrolls` all of it is built**, so give a long text from a stranger `scrolls` or the sliver.

## What is drawn

Headings, paragraphs, emphasis, struck text, code in a line, fenced and indented code, lists nested and loose, task lists (the boxes are not pressed), quotes, rules, tables,
footnotes (numbered in the order of their use and drawn at the end; a number is no link), autolinks, pictures.

- A code block and a table wider than their place scroll sideways; while one does it is a stop for Tab, and left and right scroll it. A cell's words wrap at 360.
- Code is never wrapped, and runs left to right. The copy button copies the block as it is shown.
- A paragraph, a heading and a cell run the way of their first letter; bars, markers and padding are at the start of the direction around the reader.

## Keys, screen readers, selection

- Every link is a stop for Tab and for a remote's arrows, with caney's ring on each of its lines; Enter and OK press it. With `scrolls`, Tab reaches the links that are built. A long list in stretches is told as several lists. A long text with no link scrolls by the arrows where
  its scroll view does (`lib/src/shell/ARROWS.md`).
- A screen reader hears headings with their level, links, lists and their items, checked or not, and tables as rows and cells. With an `onLink` a link also has
  the long press as its action, hinted `markdownShowAddress`: the address before it is followed.
- Selected and copied as caney's text is (`lib/src/shell/TEXT.md`): a block a line, a table's cells by tab, list marks left out, code exactly as it is.

## A text that grows

Give the same widget a longer text: what is before the last block is neither read nor built again, and a selection or a sideways scroll in it stays. The result is that of the
whole text read at once, a link reference or a footnote that comes late included. A text that does not begin with the one before it is read anew.

While a text grows:

- A link reference is used once its line has ended, as its address may still be growing; or after half a second with no more text.
- Not every change is read where a read takes long (more than 4,096 characters: the last block, or an eighth of the text where that is more). The next one then waits 1 ms for
  each 100 characters, so about 2 s for a single list or paragraph of 200,000. Where reading and drawing what was added took more than 50 ms, it waits three times as
  long as that instead if that is longer, and no more than 5 s for this. The last text is always read.

## Looks and words

```dart
class MarkdownStyle extends ThemeExtension<MarkdownStyle> {
  const MarkdownStyle({TextStyle? body, TextStyle? code, List<TextStyle>? headings, double? blockGap});
  MarkdownStyle copyWith({...}); MarkdownStyle lerp(MarkdownStyle? other, double t);
}
```

In a theme's `extensions`, or as `style:`, which is over the theme's. What is null is made from the theme's `bodyMedium`; `headings` is from level 1 on; `blockGap` is 8.
Colours are `LookTokens`'s: `text`, `muted` (quotes, the sixth heading), `accent` (links), `raised` (code in a line, a table's head), `surface` (a code block), `border`, `focus`.

Words are `ShellWords`'s: `markdownShowAddress` ('show the address'), `markdownPicture` ('Picture'), `markdownCopyCode` ('Copy the code'), `markdownFootnote(int)` ('Footnote 1'),
`copied`, `copyRefused`, and those of `openAddressText`'s dialog. caney's own pack has them in English and Spanish.

## `code.dart`

```dart
MarkdownCode codeColours({Map<CodeKind, Color>? colors, int maxChars = 128 * 1024});
```

The language is the fence's, else what the code begins as; an unknown one is plain, and so is code over `maxChars`. Equal arguments give the same function. Colours:
`keyword` accent, `type` text and bold, `literal` and `number` warning, `string` and `inserted` success, `comment` muted and slanted, `meta` between muted and accent,
`deleted` danger; `colors` replaces one by its kind.

The lexer is exported for an app that draws code itself, a line at a time:

```dart
enum CodeKind { plain, keyword, type, literal, string, number, comment, meta, inserted, deleted }
final class CodeSpan { const CodeSpan(int start, int end, CodeKind kind); }        // [start, end) of a line
typedef LexState = int;                                                            // what a line left open; 0 for nothing
(List<CodeSpan>, LexState) lexLine(CodeLanguage language, String line, [LexState state = 0]);   // the spans that are not plain

CodeLanguage? languageForInfo(String? info);    // a fence's info string: 'rust', '{.py}', 'language-ts title="x"'
CodeLanguage? languageForPath(String? path);    // by the file's name or last extension
CodeLanguage? sniffLanguage(String text);       // a `#!` line, XML, HTML, JSON, a unified diff
final List<CodeLanguage> codeLanguages;         // the table

final class CodeLanguage {
  const CodeLanguage(String id, {List<String> names, List<String> extensions, List<String> lineComments, (String, String)? blockComment,
      List<StringRule> strings, Set<String> keywords, Set<String> literals, Set<String> types, bool capitalIsType = false,
      String? metaStart, bool ignoreCase = false, bool markup = false, bool jsonKeys = false, KeyStyle keys = KeyStyle.none, bool diff = false});
}
final class StringRule { const StringRule(String open, {String? close, bool escape = true, bool multiline = false}); }
enum KeyStyle { none, colon, equals }
```
