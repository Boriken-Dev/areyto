import 'package:material_ui/material_ui.dart';

import '../api/models.dart';
import '../strings.dart';

/// A value of a facet with the values under it, for a hierarchical facet (`net`, `net/web`).
class FacetNode {
  FacetNode(this.value, this.count);

  final String value;
  int count;
  final List<FacetNode> children = [];

  String get leaf => value.split('/').last;
}

/// A hierarchical facet's counts as a tree, by the `/` between levels. A level the result does not count is made
/// with no count of its own.
List<FacetNode> facetTree(List<FacetCount> counts) {
  final byValue = <String, FacetNode>{};
  final roots = <FacetNode>[];
  FacetNode node(String value) => byValue.putIfAbsent(value, () {
    final n = FacetNode(value, 0);
    final cut = value.lastIndexOf('/');
    if (cut < 0) {
      roots.add(n);
    } else {
      node(value.substring(0, cut)).children.add(n);
    }
    return n;
  });
  for (final c in counts) {
    node(c.value).count = c.count;
  }
  return roots;
}

/// The term a picked value adds to the query, in the query's text form: `under` for a hierarchical facet, so its
/// values below count too.
String facetTerm(String facet, String value, {required bool hierarchical}) {
  final quoted = value.contains(' ') ? '"$value"' : value;
  return hierarchical ? '$facet:under:$quoted' : '$facet:$quoted';
}

/// The result's facet counts, a group per facet, each value a filter; it does not scroll itself.
class FacetFilters extends StatelessWidget {
  const FacetFilters({
    super.key,
    required this.counts,
    required this.catalog,
    required this.onPick,
    this.picked = const {},
    this.onClear,
  });

  final List<FacetCount> counts;
  final Catalog catalog;

  /// Called with the term of a value picked.
  final ValueChanged<String> onPick;
  final Set<String> picked;
  final VoidCallback? onClear;

  @override
  Widget build(BuildContext context) {
    final byFacet = <String, List<FacetCount>>{};
    for (final c in counts) {
      byFacet.putIfAbsent(c.facet, () => []).add(c);
    }
    final theme = Theme.of(context);
    return Padding(
      padding: const EdgeInsets.all(8),
      child: Column(
        crossAxisAlignment: CrossAxisAlignment.stretch,
        children: [
          Row(
            children: [
              Expanded(child: Text(strings.filters, style: theme.textTheme.titleMedium)),
              if (picked.isNotEmpty && onClear != null)
                TextButton(onPressed: onClear, child: Text(strings.clearFilters)),
            ],
          ),
          for (final MapEntry(key: facet, value: values) in byFacet.entries) ...[
            Padding(
              padding: const EdgeInsets.only(top: 8, bottom: 2),
              child: Text(catalog.facetTitle(facet), style: theme.textTheme.labelLarge),
            ),
            if (catalog.hierarchical(facet))
              for (final root in facetTree(values)) ..._tree(facet, root, 0)
            else
              for (final v in values) _value(facet, v.value, v.value, v.count, 0, hierarchical: false),
          ],
        ],
      ),
    );
  }

  Iterable<Widget> _tree(String facet, FacetNode node, int depth) sync* {
    yield _value(facet, node.value, node.leaf, node.count, depth, hierarchical: true);
    for (final child in node.children) {
      yield* _tree(facet, child, depth + 1);
    }
  }

  Widget _value(String facet, String value, String shown, int count, int depth, {required bool hierarchical}) {
    final term = facetTerm(facet, value, hierarchical: hierarchical);
    return InkWell(
      key: ValueKey('facet:$facet:$value'),
      onTap: () => onPick(term),
      child: Padding(
        padding: EdgeInsets.only(left: 8.0 + depth * 14, right: 8),
        child: ConstrainedBox(
          constraints: const BoxConstraints(minHeight: 44),
          child: Row(
            children: [
              Expanded(
                child: Text(
                  shown,
                  overflow: TextOverflow.ellipsis,
                  style: picked.contains(term) ? const TextStyle(fontWeight: FontWeight.bold) : null,
                ),
              ),
              if (picked.contains(term))
                const Padding(padding: EdgeInsets.only(right: 8), child: Icon(Icons.check, size: 18)),
              if (count > 0) Text('$count'),
            ],
          ),
        ),
      ),
    );
  }
}
