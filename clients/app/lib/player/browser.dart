import 'package:material_ui/material_ui.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../strings.dart';
import '../views/failed.dart';
import '../views/icon.dart';

/// The chrome of a container: its parts as a list, each opened on its own, and "play all".
class PartsBrowser extends StatefulWidget {
  const PartsBrowser({super.key, required this.item, required this.api, this.onOpen, this.onPlayAll});

  final Item item;
  final AreytoApi api;
  final ValueChanged<Item>? onOpen;
  final ValueChanged<List<Item>>? onPlayAll;

  @override
  State<PartsBrowser> createState() => _PartsBrowserState();
}

class _PartsBrowserState extends State<PartsBrowser> {
  List<Item>? _parts;
  ApiRefusal? _error;

  @override
  void initState() {
    super.initState();
    _read();
  }

  Future<void> _read() async {
    setState(() => _error = null);
    try {
      final parts = await widget.api.parts(widget.item.ref);
      if (mounted) setState(() => _parts = parts);
    } on ApiRefusal catch (e) {
      if (mounted) setState(() => _error = e);
    }
  }

  @override
  Widget build(BuildContext context) {
    if (_error case final ApiRefusal error) return LoadFailed(error: error, onRetry: _read);
    final parts = _parts;
    if (parts == null) return Center(child: Text(strings.loading));
    if (parts.isEmpty) return Center(child: Text(strings.empty));
    return Column(
      crossAxisAlignment: CrossAxisAlignment.start,
      children: [
        if (widget.onPlayAll != null)
          Padding(
            padding: const EdgeInsets.all(8),
            child: FilledButton.icon(
              onPressed: () => widget.onPlayAll!(parts),
              icon: const Icon(Icons.playlist_play),
              label: Text(strings.playAll),
            ),
          ),
        Expanded(
          child: ListView(
            children: [
              for (final p in parts)
                ListTile(
                  leading: ItemIcon(icon: p.icon, size: 24, headers: widget.api.headers),
                  title: Text(p.title ?? strings.untitled),
                  onTap: widget.onOpen == null ? null : () => widget.onOpen!(p),
                ),
            ],
          ),
        ),
      ],
    );
  }
}
