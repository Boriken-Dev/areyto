import 'package:material_ui/material_ui.dart';
import 'package:flutter/services.dart';

import '../api/models.dart';
import '../strings.dart';
import 'picture_keys.dart';

/// Draws one unit of a sequence (a page), however the target that reads it gets its pixels.
abstract interface class PageSource {
  Widget page(BuildContext context, int index);
}

/// The units shown together, in reading order: one at a time, or two at a time from the first or after the cover. A
/// unit marked `double` or `cover` is always shown alone.
List<List<int>> spreadsOf(SequenceShape shape) {
  final spreads = <List<int>>[];
  bool alone(int i) {
    final f = shape.flags(i);
    return f.double || f.cover;
  }

  var i = 0;
  while (i < shape.count) {
    final single =
        shape.spreads == 'none' ||
        shape.direction == 'ttb' ||
        alone(i) ||
        (shape.spreads == 'pairs_after_cover' && i == 0);
    if (!single && i + 1 < shape.count && !alone(i + 1)) {
      spreads.add([i, i + 1]);
      i += 2;
    } else {
      spreads.add([i]);
      i += 1;
    }
  }
  return spreads;
}

/// A reader for a sequence: a page or a spread at a time, in the item's direction. Reading right to left, the next
/// page is on the left and so is the button that turns to it; the arrow keys follow the page.
class PageReader extends StatefulWidget {
  const PageReader({super.key, required this.shape, required this.pages, this.initial = 0, this.onTurn});

  final SequenceShape shape;
  final PageSource pages;

  /// The unit to open at.
  final int initial;

  /// Told the first unit of the spread turned to; the last unit for the last spread.
  final ValueChanged<int>? onTurn;

  @override
  State<PageReader> createState() => _PageReaderState();
}

class _PageReaderState extends State<PageReader> {
  late List<List<int>> _spreads;
  late int _at;

  /// Where the arrows are asked for while what holds the reader keeps the keyboard; null where nothing does.
  PictureKeys? _held;

  @override
  void didChangeDependencies() {
    super.didChangeDependencies();
    _held = PictureKeysScope.maybeOf(context)?..use = _key;
  }

  @override
  void dispose() {
    if (_held?.use == _key) _held!.use = null;
    super.dispose();
  }

  @override
  void initState() {
    super.initState();
    _spreads = spreadsOf(widget.shape);
    _at = _spreads.indexWhere((s) => s.contains(widget.initial)).clamp(0, _spreads.length);
  }

  @override
  void didUpdateWidget(PageReader old) {
    super.didUpdateWidget(old);
    if (old.shape != widget.shape) {
      _spreads = spreadsOf(widget.shape);
      _at = _at.clamp(0, _spreads.isEmpty ? 0 : _spreads.length - 1);
    }
  }

  bool get _rtl => widget.shape.direction == 'rtl';

  void _turn(int by) {
    final at = (_at + by).clamp(0, _spreads.length - 1);
    if (at == _at) return;
    setState(() => _at = at);
    // The last spread reports its last unit: the sequence's end.
    widget.onTurn?.call(at == _spreads.length - 1 ? _spreads[at].last : _spreads[at].first);
  }

  KeyEventResult _key(FocusNode node, KeyEvent event) {
    if (event is! KeyDownEvent) return KeyEventResult.ignored;
    final left = event.logicalKey == LogicalKeyboardKey.arrowLeft;
    final right = event.logicalKey == LogicalKeyboardKey.arrowRight;
    if (!left && !right) return KeyEventResult.ignored;
    _turn(left == _rtl ? 1 : -1);
    return KeyEventResult.handled;
  }

  @override
  Widget build(BuildContext context) {
    if (_spreads.isEmpty) return Center(child: Text(strings.empty));
    final spread = _spreads[_at];
    final paired = widget.shape.spreads != 'none';
    final onlyOne = spread.length == 1 && !widget.shape.flags(spread.single).double;
    final ordered = _rtl ? spread.reversed.toList() : spread;
    final next = IconButton(
      tooltip: strings.next,
      icon: Icon(_rtl ? Icons.chevron_left : Icons.chevron_right),
      onPressed: _at < _spreads.length - 1 ? () => _turn(1) : null,
    );
    final previous = IconButton(
      tooltip: strings.previous,
      icon: Icon(_rtl ? Icons.chevron_right : Icons.chevron_left),
      onPressed: _at > 0 ? () => _turn(-1) : null,
    );
    return Focus(
      // Held in a player, the keyboard stays there, and the arrows are asked of this by [PictureKeys].
      autofocus: _held == null,
      onKeyEvent: _key,
      child: Column(
        children: [
          Expanded(
            child: Row(
              children: [
                _rtl ? next : previous,
                Expanded(
                  child: Row(
                    key: const ValueKey('spread'),
                    mainAxisAlignment: MainAxisAlignment.center,
                    children: [
                      if (paired && onlyOne) const Spacer(),
                      for (final i in ordered)
                        Expanded(
                          flex: paired && onlyOne ? 2 : 1,
                          child: KeyedSubtree(key: ValueKey('page:$i'), child: widget.pages.page(context, i)),
                        ),
                      if (paired && onlyOne) const Spacer(),
                    ],
                  ),
                ),
                _rtl ? previous : next,
              ],
            ),
          ),
          Padding(padding: const EdgeInsets.all(4), child: Text(strings.pageOf(spread.first + 1, widget.shape.count))),
        ],
      ),
    );
  }
}
