import 'dart:math' as math;

import 'package:flutter/rendering.dart';
import 'package:material_ui/material_ui.dart';

/// A lazy list of rows of items that keeps the item at its top there when the rows are laid out anew, as when the
/// window's width or the number of columns changes. A new [question] starts from the top.
///
/// The rows grow both ways from one of them, so that row is at a known place without the rows before it being laid out.
class KeptRows extends StatefulWidget {
  const KeptRows({
    super.key,
    required this.ids,
    required this.starts,
    required this.row,
    required this.shape,
    required this.height,
    this.lowest = 24,
    this.question,
    this.padding = EdgeInsets.zero,
    this.footer,
    this.controller,
  });

  /// The items, in order.
  final List<String> ids;

  /// The index in [ids] of each row's first item.
  final List<int> starts;

  /// The row of that number.
  final IndexedWidgetBuilder row;

  /// What the rows' sizes follow; two equal ones lay the same items out alike.
  final Object shape;

  /// The height the rows are seen through.
  final double height;

  /// No row is lower than this.
  final double lowest;

  /// What the items answer: another one is read from the top.
  final Object? question;

  /// Around all the rows, scrolled with them.
  final EdgeInsets padding;

  /// What follows the last row.
  final Widget? footer;

  final ScrollController? controller;

  @override
  State<KeptRows> createState() => _KeptRowsState();
}

class _KeptRowsState extends State<KeptRows> {
  ScrollController? _own;
  ScrollController get _controller => widget.controller ?? (_own ??= ScrollController());

  /// The row the list grows from: the one at scroll offset zero.
  int _center = 0;

  /// The slivers before and after [_center]; new keys lay them out afresh.
  GlobalKey _before = GlobalKey();
  GlobalKey _after = GlobalKey();

  /// The item the person last had at the top, and where it was among the items.
  String? _top;
  int _topAt = 0;

  /// Whether the list is being moved by this widget, which is not the person's doing.
  bool _moving = false;
  bool _looking = false;

  /// How often the rows were laid out anew: a scroll begun before the last time is given up.
  int _layouts = 0;

  int get _count => widget.starts.length + (widget.footer == null ? 0 : 1);

  /// The last row the list may grow from, so that what follows it fills the window.
  int get _lastCenter => math.max(0, _count - (widget.height / math.max(widget.lowest, 1)).ceil() - 1);

  int _rowOf(int item) {
    var low = 0, high = widget.starts.length - 1;
    while (low < high) {
      final middle = (low + high + 1) >> 1;
      widget.starts[middle] <= item ? low = middle : high = middle - 1;
    }
    return math.max(low, 0);
  }

  String? _first(List<String> ids, List<int> starts, int row) => row < starts.length ? ids[starts[row]] : null;

  @override
  void didUpdateWidget(KeptRows old) {
    super.didUpdateWidget(old);
    if (widget.question != old.question) {
      _top = null;
      _topAt = 0;
      _layOut(0);
      return;
    }
    if (widget.shape != old.shape) {
      _keep();
      return;
    }
    final changed = !identical(widget.ids, old.ids) && !_same(widget.ids, old.ids);
    if (changed) {
      // Rows added or taken away above: the list grows from the same item where it is now. A new order keeps the place.
      final first = _first(old.ids, old.starts, _center);
      if (_center > 0 && first != null && widget.ids.length != old.ids.length) {
        final at = widget.ids.indexOf(first);
        _center = math.min(at < 0 ? _center : _rowOf(at), math.max(0, widget.starts.length - 1));
      }
      _lookSoon();
    }
    if (_center > _lastCenter) _keep();
  }

  static bool _same(List<String> a, List<String> b) {
    if (a.length != b.length) return false;
    for (var i = 0; i < a.length; i++) {
      if (a[i] != b[i]) return false;
    }
    return true;
  }

  /// Lays the rows out so that the item the person had at the top is at the top.
  void _keep() {
    var at = _top == null ? -1 : widget.ids.indexOf(_top!);
    if (at < 0) at = math.min(_topAt, widget.ids.length - 1);
    final row = at <= 0 ? 0 : _rowOf(at);
    _layOut(row);
  }

  /// Grows the list from [row], or from as near it as fills the window, and brings [row] to the top.
  void _layOut(int row) {
    _center = math.min(row, _lastCenter);
    _before = GlobalKey();
    _after = GlobalKey();
    if (_controller.hasClients) _controller.position.correctPixels(0);
    final layout = ++_layouts;
    _moving = row != _center;
    if (_moving) _afterFrame(() => _bring(row, layout, 0));
  }

  void _afterFrame(VoidCallback then) {
    WidgetsBinding.instance
      ..addPostFrameCallback((_) {
        if (!mounted) return;
        _controller.hasClients ? then() : _moving = _looking = false;
      })
      ..ensureVisualUpdate();
  }

  /// The rows laid out in the sliver of [key], each with where it begins in the list and its height.
  Iterable<(int, double, double)> _laid(GlobalKey key, {required bool before}) sync* {
    final sliver = key.currentContext?.findRenderObject();
    if (sliver is! RenderSliverMultiBoxAdaptor) return;
    for (var child = sliver.firstChild; child != null; child = sliver.childAfter(child)) {
      final data = child.parentData! as SliverMultiBoxAdaptorParentData;
      final offset = data.layoutOffset, index = data.index;
      if (offset == null || index == null || !child.hasSize) continue;
      final extent = child.size.height;
      yield before ? (_center - 1 - index, -offset - extent, extent) : (_center + index, offset, extent);
    }
  }

  /// Scrolls to [row], which the list does not grow from: a row not laid out yet is come to by those that are.
  void _bring(int row, int layout, int tries) {
    if (layout != _layouts) return;
    final position = _controller.position;
    double? at;
    var (reached, farthest) = (-1, position.pixels);
    for (final (index, top, _) in _laid(_after, before: false)) {
      if (index == row) at = top;
      if (index > reached) (reached, farthest) = (index, top);
    }
    final from = position.pixels;
    _controller.jumpTo(math.min(at ?? farthest, position.maxScrollExtent));
    // Again while it gets closer: how far the list goes is learnt as its rows are laid out.
    if (tries < 40 && position.pixels != from && (at == null || position.pixels < at)) {
      _afterFrame(() => _bring(row, layout, tries + 1));
    } else {
      _moving = false;
    }
  }

  /// Notes which item is at the top, once the frame has laid out what is in view.
  void _lookSoon() {
    if (_looking) return;
    _looking = true;
    _afterFrame(() {
      _looking = false;
      if (!_moving) _look();
    });
  }

  void _look() {
    final pixels = _controller.position.pixels;
    int? top;
    for (final (row, begins, extent) in [..._laid(_before, before: true), ..._laid(_after, before: false)]) {
      if (row < widget.starts.length && begins + extent / 2 > pixels && (top == null || row < top)) top = row;
    }
    if (top == null) return;
    // An item kept from before stays the one while its row is the top one, so that turning and turning back finds it.
    final from = widget.starts[top];
    final to = top + 1 < widget.starts.length ? widget.starts[top + 1] : widget.ids.length;
    final kept = _top == null ? -1 : widget.ids.indexOf(_top!);
    if (kept >= from && kept < to) return;
    _top = widget.ids[from];
    _topAt = from;
  }

  @override
  void dispose() {
    _own?.dispose();
    super.dispose();
  }

  Widget? _build(BuildContext context, int row) {
    if (row < 0 || row >= _count) return null;
    final padding = widget.padding;
    return Padding(
      padding: EdgeInsets.only(
        left: padding.left,
        right: padding.right,
        top: row == 0 ? padding.top : 0,
        bottom: row == _count - 1 ? padding.bottom : 0,
      ),
      child: row < widget.starts.length ? widget.row(context, row) : widget.footer,
    );
  }

  @override
  Widget build(BuildContext context) {
    final center = math.min(_center, math.max(0, _count - 1));
    return NotificationListener<ScrollNotification>(
      onNotification: (n) {
        if (n.depth == 0 && !_moving) _lookSoon();
        return false;
      },
      child: CustomScrollView(
        controller: _controller,
        center: _after,
        slivers: [
          SliverList(
            key: _before,
            delegate: SliverChildBuilderDelegate((c, i) => _build(c, center - 1 - i), childCount: center),
          ),
          SliverList(
            key: _after,
            delegate: SliverChildBuilderDelegate((c, i) => _build(c, center + i), childCount: _count - center),
          ),
        ],
      ),
    );
  }
}
