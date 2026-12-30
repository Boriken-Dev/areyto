import 'dart:math' as math;

import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../strings.dart';
import 'failed.dart';

/// Positions for [ids] in a unit square, force-directed (Fruchterman and Reingold): linked nodes pull together, all
/// push apart. Deterministic: the same graph lays out the same way.
Map<String, Offset> layoutGraph(List<String> ids, List<Relation> edges, {int rounds = 120}) {
  final n = ids.length;
  if (n == 0) return {};
  final pos = <String, Offset>{
    for (var i = 0; i < n; i++)
      ids[i]: Offset(0.5 + 0.4 * math.cos(2 * math.pi * i / n), 0.5 + 0.4 * math.sin(2 * math.pi * i / n)),
  };
  final k = math.sqrt(1 / n);
  var heat = 0.1;
  for (var r = 0; r < rounds; r++) {
    final move = {for (final id in ids) id: Offset.zero};
    for (var i = 0; i < n; i++) {
      for (var j = i + 1; j < n; j++) {
        final d = pos[ids[i]]! - pos[ids[j]]!;
        final dist = math.max(d.distance, 1e-4);
        final push = d / dist * (k * k / dist);
        move[ids[i]] = move[ids[i]]! + push;
        move[ids[j]] = move[ids[j]]! - push;
      }
    }
    for (final e in edges) {
      final a = pos[e.from], b = pos[e.to];
      if (a == null || b == null || e.from == e.to) continue;
      final d = a - b;
      final dist = math.max(d.distance, 1e-4);
      final pull = d / dist * (dist * dist / k);
      move[e.from] = move[e.from]! - pull;
      move[e.to] = move[e.to]! + pull;
    }
    for (final id in ids) {
      final m = move[id]!;
      final step = m.distance == 0 ? Offset.zero : m / m.distance * math.min(m.distance, heat);
      final p = pos[id]! + step;
      pos[id] = Offset(p.dx.clamp(0.0, 1.0), p.dy.clamp(0.0, 1.0));
    }
    heat *= 0.97;
  }
  return pos;
}

/// The set's entities and their relations, force-directed, the most connected first and at most [cap] at a time.
class GraphView extends StatefulWidget {
  const GraphView({super.key, required this.api, required this.query, this.cap = 200});

  final AreytoApi api;
  final String query;

  /// How many nodes are drawn before "show more".
  final int cap;

  @override
  State<GraphView> createState() => _GraphViewState();
}

class _GraphViewState extends State<GraphView> {
  Graph? _graph;
  ApiRefusal? _error;
  late int _shown = widget.cap;

  /// Counts what was asked: an answer to an earlier question than the last is dropped.
  int _asked = 0;

  @override
  void initState() {
    super.initState();
    _load();
  }

  @override
  void didUpdateWidget(GraphView old) {
    super.didUpdateWidget(old);
    if (old.query != widget.query) _load();
  }

  Future<void> _load() async {
    final asked = ++_asked;
    setState(() => _error = null);
    try {
      final g = await widget.api.graph(query: widget.query);
      if (mounted && asked == _asked) setState(() => _graph = g);
    } on ApiRefusal catch (e) {
      if (!mounted || asked != _asked) return;
      setState(() {
        _graph = null;
        _error = e;
      });
    }
  }

  @override
  Widget build(BuildContext context) {
    if (_error case final ApiRefusal error) return LoadFailed(error: error, onRetry: _load);
    final g = _graph;
    if (g == null) return Center(child: Text(strings.loading));
    if (g.nodes.isEmpty) return Center(child: Text(strings.empty));
    final degree = <String, int>{};
    for (final e in g.edges) {
      degree[e.from] = (degree[e.from] ?? 0) + 1;
      degree[e.to] = (degree[e.to] ?? 0) + 1;
    }
    final order = [...g.nodes];
    // Dart's sort is not stable: the index breaks ties so equal nodes keep the node's order.
    final index = {for (var i = 0; i < g.nodes.length; i++) g.nodes[i].id: i};
    order.sort((a, b) {
      final by = (degree[b.id] ?? 0).compareTo(degree[a.id] ?? 0);
      return by != 0 ? by : index[a.id]!.compareTo(index[b.id]!);
    });
    final shown = order.take(_shown).toList();
    final ids = {for (final n in shown) n.id};
    final edges = g.edges.where((e) => ids.contains(e.from) && ids.contains(e.to)).toList();
    final at = layoutGraph([for (final n in shown) n.id], edges);
    final hidden = g.nodes.length - shown.length;
    final theme = Theme.of(context);
    return Column(
      children: [
        Expanded(
          child: LayoutBuilder(
            builder: (context, box) {
              const pad = 48.0;
              Offset place(String id) {
                final p = at[id]!;
                return Offset(pad + p.dx * (box.maxWidth - 2 * pad), pad + p.dy * (box.maxHeight - 2 * pad));
              }

              return Stack(
                children: [
                  Positioned.fill(
                    child: CustomPaint(
                      key: const ValueKey('graph-edges'),
                      painter: GraphEdgePainter(
                        edges: edges,
                        at: {for (final id in ids) id: place(id)},
                        color: theme.colorScheme.outline,
                      ),
                    ),
                  ),
                  for (final n in shown)
                    Positioned(
                      left: place(n.id).dx - 40,
                      top: place(n.id).dy - 12,
                      width: 80,
                      child: Tooltip(
                        message: n.type,
                        child: Container(
                          key: ValueKey('node:${n.id}'),
                          padding: const EdgeInsets.symmetric(horizontal: 6, vertical: 2),
                          decoration: BoxDecoration(
                            color: theme.colorScheme.secondaryContainer,
                            borderRadius: BorderRadius.circular(12),
                          ),
                          child: Text(n.label, textAlign: TextAlign.center, overflow: TextOverflow.ellipsis),
                        ),
                      ),
                    ),
                ],
              );
            },
          ),
        ),
        if (hidden > 0)
          TextButton(
            onPressed: () => setState(() => _shown += widget.cap),
            child: Text(strings.moreOf(math.min(hidden, widget.cap))),
          ),
      ],
    );
  }
}

/// Draws the graph's edges between the places its nodes were laid at, thicker for a heavier relation.
class GraphEdgePainter extends CustomPainter {
  GraphEdgePainter({required this.edges, this.at = const {}, this.color = const Color(0xFF888888)});

  final List<Relation> edges;
  final Map<String, Offset> at;
  final Color color;

  @override
  void paint(Canvas canvas, Size size) {
    final most = edges.fold<double>(1, (m, e) => math.max(m, e.weight ?? 1));
    for (final e in edges) {
      final a = at[e.from], b = at[e.to];
      if (a == null || b == null) continue;
      final paint = Paint()
        ..color = color
        ..strokeWidth = 1 + 3 * ((e.weight ?? 1) / most);
      canvas.drawLine(a, b, paint);
    }
  }

  @override
  bool shouldRepaint(GraphEdgePainter oldDelegate) => oldDelegate.edges != edges || oldDelegate.at != at;
}
