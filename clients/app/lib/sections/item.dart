import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../strings.dart';
import '../targets/registry.dart';

/// One item: played as its shape calls for, with each facet value and where it came from beside it.
class ItemPage extends StatefulWidget {
  const ItemPage({super.key, required this.item, required this.api, required this.registry, this.catalog});

  final Item item;
  final AreytoApi api;
  final TargetRegistry registry;
  final Catalog? catalog;

  @override
  State<ItemPage> createState() => _ItemPageState();
}

class _ItemPageState extends State<ItemPage> {
  ItemDetail? _detail;

  @override
  void initState() {
    super.initState();
    widget.api.item(widget.item.ref).then((d) {
      if (mounted) setState(() => _detail = d);
    }, onError: (Object _) {});
  }

  void _open(Item part) => Navigator.of(context).push(
    MaterialPageRoute<void>(
      builder: (_) => ItemPage(item: part, api: widget.api, registry: widget.registry, catalog: widget.catalog),
    ),
  );

  @override
  Widget build(BuildContext context) {
    final values = _detail?.values ?? const <FacetValue>[];
    final catalog = widget.catalog;
    final wide = MediaQuery.sizeOf(context).width >= 900;
    final player = ItemPlayer(item: widget.item, registry: widget.registry, api: widget.api, onOpen: _open);
    final facts = ListView(
      padding: const EdgeInsets.all(12),
      children: [
        for (final v in values)
          ListTile(
            dense: true,
            title: Text(catalog?.facetTitle(v.facet) ?? v.facet),
            subtitle: Text(v.shown),
            trailing: v.source == null ? null : Text(v.source!, style: Theme.of(context).textTheme.bodySmall),
          ),
      ],
    );
    return Scaffold(
      appBar: AppBar(title: Text(widget.item.title ?? strings.untitled)),
      body: wide
          ? Row(
              children: [
                Expanded(flex: 3, child: player),
                const VerticalDivider(width: 1),
                SizedBox(width: 320, child: facts),
              ],
            )
          : Column(
              children: [
                Expanded(flex: 3, child: player),
                const Divider(height: 1),
                Expanded(flex: 2, child: facts),
              ],
            ),
    );
  }
}
