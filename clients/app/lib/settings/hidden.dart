// The items the person hid, each shown again by its button.

import 'package:caney/shell.dart' show EmptyState;
import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../strings.dart';
import '../views/artwork.dart';
import '../views/failed.dart';

/// The node's query for what the person hid, which answers what is under each too.
const String hiddenQuery = 'visibility:mine';

class HiddenSettings extends StatefulWidget {
  const HiddenSettings({super.key, required this.api, this.onShown});

  final AreytoApi api;

  /// Told when an item was shown again.
  final VoidCallback? onShown;

  @override
  State<HiddenSettings> createState() => _HiddenSettingsState();
}

class _HiddenSettingsState extends State<HiddenSettings> {
  List<Item>? _items;
  String? _failed;

  /// The items being shown again, whose buttons wait meanwhile.
  final Set<String> _showing = {};

  @override
  void initState() {
    super.initState();
    _read();
  }

  /// Reads every page, keeping what the person hid itself: what is only under one of those comes back with it.
  Future<void> _read() async {
    setState(() => _failed = null);
    try {
      final hidden = <Item>[];
      var read = 0;
      while (true) {
        final page = await widget.api.items(query: hiddenQuery, offset: read);
        if (!mounted) return;
        hidden.addAll(page.items.where((i) => i.hiddenForMe));
        read += page.items.length;
        if (page.items.isEmpty || read >= page.total) break;
      }
      hidden.sort((a, b) => _title(a).toLowerCase().compareTo(_title(b).toLowerCase()));
      setState(() => _items = hidden);
    } on ApiRefusal catch (e) {
      if (mounted && !e.unauthorized) setState(() => _failed = e.message);
    }
  }

  String _title(Item item) => item.title ?? strings.untitled;

  Future<void> _show(Item item) async {
    setState(() => _showing.add(item.ref));
    try {
      await widget.api.setHidden(item.ref, false);
      widget.onShown?.call();
      if (mounted) setState(() => _items?.removeWhere((i) => i.ref == item.ref));
    } on ApiRefusal catch (e) {
      if (mounted && !e.unauthorized) {
        ScaffoldMessenger.of(context).showSnackBar(SnackBar(content: Text(failureWords(e))));
      }
    }
    if (mounted) setState(() => _showing.remove(item.ref));
  }

  @override
  Widget build(BuildContext context) {
    if (_failed case final why?) {
      return EmptyState(
        title: strings.couldNotRead,
        body: why,
        problem: true,
        actions: [FilledButton(key: const ValueKey('try-again'), onPressed: _read, child: Text(strings.tryAgain))],
      );
    }
    final items = _items;
    if (items == null) return Center(child: CircularProgressIndicator(semanticsLabel: strings.loading));
    return Align(
      alignment: Alignment.topCenter,
      child: ConstrainedBox(
        constraints: const BoxConstraints(maxWidth: 720),
        child: ListView.builder(
          key: const ValueKey('hidden-page'),
          padding: const EdgeInsets.symmetric(vertical: 8),
          itemCount: items.isEmpty ? 1 : items.length,
          itemBuilder: (context, i) => items.isEmpty
              ? Padding(padding: const EdgeInsets.all(16), child: Text(strings.nothingHidden))
              : _row(items[i]),
        ),
      ),
    );
  }

  Widget _row(Item item) => ListTile(
    key: ValueKey('hidden:${item.ref}'),
    leading: SizedBox(
      width: 40,
      height: 56,
      child: ItemArt(item: item, api: widget.api, roles: ArtUse.tall, iconSize: 24),
    ),
    title: Text(_title(item), maxLines: 2, overflow: TextOverflow.ellipsis),
    trailing: TextButton(
      key: ValueKey('show:${item.ref}'),
      onPressed: _showing.contains(item.ref) ? null : () => _show(item),
      child: Text(strings.showAgain, semanticsLabel: strings.showAgainOf(_title(item))),
    ),
  );
}
