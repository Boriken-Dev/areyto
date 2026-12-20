import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../strings.dart';

/// The histogram's units, coarsest first: a bucket of one opens to the next.
const List<String> timelineUnits = ['year', 'month', 'day'];

/// The node's histogram of the set's times as bars; a bar opens to its finer unit, down to days.
class TimelineView extends StatefulWidget {
  const TimelineView({super.key, required this.api, required this.query});

  final AreytoApi api;
  final String query;

  @override
  State<TimelineView> createState() => _TimelineViewState();
}

class _TimelineViewState extends State<TimelineView> {
  /// The buckets opened, coarsest first: each narrows the query to its span.
  final List<String> _within = [];
  Timeline? _timeline;
  Object? _error;

  String get _unit => timelineUnits[_within.length.clamp(0, timelineUnits.length - 1)];

  String get _query => [widget.query, for (final w in _within) 'time:during:$w'].where((t) => t.isNotEmpty).join(' ');

  @override
  void initState() {
    super.initState();
    _load();
  }

  @override
  void didUpdateWidget(TimelineView old) {
    super.didUpdateWidget(old);
    if (old.query != widget.query) {
      _within.clear();
      _load();
    }
  }

  Future<void> _load() async {
    try {
      final t = await widget.api.timeline(query: _query, unit: _unit);
      if (mounted) setState(() => _timeline = t);
    } on ApiRefusal catch (e) {
      if (mounted) setState(() => _error = e);
    }
  }

  void _open(String label) {
    if (_within.length >= timelineUnits.length - 1) return;
    setState(() => _within.add(label));
    _load();
  }

  void _back() {
    setState(_within.removeLast);
    _load();
  }

  @override
  Widget build(BuildContext context) {
    if (_error != null) return Center(child: Text('$_error'));
    final t = _timeline;
    if (t == null) return Center(child: Text(strings.loading));
    final most = t.buckets.fold<int>(1, (m, b) => b.count > m ? b.count : m);
    final theme = Theme.of(context);
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        Row(
          children: [
            if (_within.isNotEmpty)
              IconButton(tooltip: strings.zoomOut, icon: const Icon(Icons.zoom_out), onPressed: _back),
            Padding(
              padding: const EdgeInsets.all(8),
              child: Text(_within.isEmpty ? '' : _within.last, style: theme.textTheme.titleSmall),
            ),
          ],
        ),
        Expanded(
          child: t.buckets.isEmpty
              ? Center(child: Text(strings.empty))
              : LayoutBuilder(
                  builder: (context, box) {
                    final room = (box.maxHeight - 48).clamp(8.0, double.infinity);
                    return ListView(
                      scrollDirection: Axis.horizontal,
                      padding: const EdgeInsets.symmetric(horizontal: 12),
                      children: [
                        for (final b in t.buckets)
                          InkWell(
                            key: ValueKey('bucket:${b.label}'),
                            onTap: () => _open(b.label),
                            child: Padding(
                              padding: const EdgeInsets.symmetric(horizontal: 3),
                              child: Column(
                                mainAxisAlignment: MainAxisAlignment.end,
                                children: [
                                  Text('${b.count}', style: theme.textTheme.bodySmall),
                                  Container(
                                    key: ValueKey('bar:${b.label}'),
                                    width: 36,
                                    height: room * b.count / most,
                                    color: theme.colorScheme.primary,
                                  ),
                                  Text(b.label, style: theme.textTheme.bodySmall),
                                ],
                              ),
                            ),
                          ),
                      ],
                    );
                  },
                ),
        ),
      ],
    );
  }
}
