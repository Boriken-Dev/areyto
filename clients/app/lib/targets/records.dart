import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../player/progress.dart';
import '../strings.dart';
import 'target.dart';

/// The rows a records target reads from a session: its columns, how many rows there are now, and a range of them.
/// It notifies when the count changes, as a live item's clock adds rows.
abstract class RowSource extends ChangeNotifier {
  List<String> get columns;

  int get count;

  Future<List<List<Object?>>> rows(int offset, int count);

  /// The table drew its last row: a source that reads ahead in pages reads the next one.
  void reachedEnd() {}
}

/// A virtual table over a [RowSource]: only the rows in view are read, a page at a time. Live, it follows the clock,
/// keeping the newest row in view until the person scrolls back, and offers to follow again.
class RecordsView extends StatefulWidget {
  const RecordsView({super.key, required this.source, this.live = false, this.rowHeight = 28, this.page = 100});

  final RowSource source;
  final bool live;
  final double rowHeight;

  /// How many rows are read at once.
  final int page;

  @override
  State<RecordsView> createState() => _RecordsViewState();
}

class _RecordsViewState extends State<RecordsView> {
  final ScrollController _scroll = ScrollController();
  final Map<int, List<Object?>> _rows = {};
  final Set<int> _asked = {};
  late bool _follow = widget.live;

  @override
  void initState() {
    super.initState();
    widget.source.addListener(_changed);
    // Rows the source read before the table was shown are followed too.
    if (_follow) WidgetsBinding.instance.addPostFrameCallback((_) => _toEnd());
  }

  @override
  void didUpdateWidget(RecordsView old) {
    super.didUpdateWidget(old);
    if (old.source != widget.source) {
      old.source.removeListener(_changed);
      widget.source.addListener(_changed);
      _rows.clear();
      _asked.clear();
    }
  }

  @override
  void dispose() {
    widget.source.removeListener(_changed);
    _scroll.dispose();
    super.dispose();
  }

  void _changed() {
    if (!mounted) return;
    setState(() {});
    if (_follow) WidgetsBinding.instance.addPostFrameCallback((_) => _toEnd());
  }

  void _toEnd() {
    if (!mounted || !_scroll.hasClients) return;
    _scroll.jumpTo(_scroll.position.maxScrollExtent);
  }

  List<Object?>? _row(int index) {
    final cached = _rows[index];
    if (cached != null) return cached;
    final start = index - index % widget.page;
    if (_asked.add(start)) {
      widget.source.rows(start, widget.page).then((rows) {
        if (!mounted) return;
        setState(() {
          for (var i = 0; i < rows.length; i++) {
            _rows[start + i] = rows[i];
          }
          // A short page is asked again once the source has more of it.
          if (rows.length < widget.page) _asked.remove(start);
        });
      });
    }
    return null;
  }

  bool _scrolled(ScrollNotification n) {
    // A person scrolling back stops following; reaching the end again resumes it.
    if (widget.live && n is UserScrollNotification) {
      final atEnd = n.metrics.pixels >= n.metrics.maxScrollExtent - widget.rowHeight;
      if (_follow != atEnd) setState(() => _follow = atEnd);
    }
    return false;
  }

  @override
  Widget build(BuildContext context) {
    final theme = Theme.of(context);
    final columns = widget.source.columns;
    Widget cells(List<Object?>? values, {TextStyle? style}) => Row(
      children: [
        for (var c = 0; c < columns.length; c++)
          Expanded(
            child: Padding(
              padding: const EdgeInsets.symmetric(horizontal: 6),
              child: Text(
                values == null || c >= values.length ? '' : '${values[c] ?? ''}',
                maxLines: 1,
                overflow: TextOverflow.ellipsis,
                style: style,
              ),
            ),
          ),
      ],
    );
    return Column(
      children: [
        Container(
          color: theme.colorScheme.surfaceContainerHigh,
          height: widget.rowHeight,
          child: Row(
            children: [
              Expanded(child: cells(columns, style: theme.textTheme.labelLarge)),
              if (widget.live && !_follow)
                TextButton(
                  onPressed: () {
                    setState(() => _follow = true);
                    _toEnd();
                  },
                  child: Text(strings.followClock),
                ),
            ],
          ),
        ),
        Expanded(
          child: NotificationListener<ScrollNotification>(
            onNotification: _scrolled,
            child: ListView.builder(
              controller: _scroll,
              itemExtent: widget.rowHeight,
              itemCount: widget.source.count,
              itemBuilder: (context, i) {
                if (i == widget.source.count - 1) widget.source.reachedEnd();
                return cells(_row(i));
              },
            ),
          ),
        ),
      ],
    );
  }
}

/// Finds what reads an item's rows, or `null` when nothing the app holds does.
typedef RowSourceFactory = RowSource? Function(Item item);

/// Rows that follow the item's clock (output `records`): packets, lines, samples, as a virtual table.
class RecordsTarget implements RenderTarget {
  const RecordsTarget(this.sources);

  /// What the app can read rows from: render providers the app hosts.
  final List<RowSourceFactory> sources;

  RowSource? _source(Item item) {
    for (final find in sources) {
      final s = find(item);
      if (s != null) return s;
    }
    return null;
  }

  @override
  String get id => 'records';

  @override
  String get output => 'records';

  @override
  Fit fit(Item item) => _source(item) != null ? const Fit(direct: true) : Fit(reason: strings.noTarget);

  @override
  Widget open(BuildContext context, Item item, AreytoApi api, {ProgressKeeper? progress}) {
    final source = _source(item);
    if (source == null) return Center(child: Text(strings.noTarget));
    return RecordsView(source: source, live: item.shape.live);
  }
}
