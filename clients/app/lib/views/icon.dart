import 'package:material_ui/material_ui.dart';

import '../api/models.dart';

/// The key of the generic icon, drawn for an item with no symbol the app knows and no picture.
const Key genericIconKey = ValueKey('generic-icon');

/// The symbols an item's icon may name, drawn with the platform's icon font. A symbol is a drawing, not a type: a
/// provider names the one that looks like its items.
const Map<String, IconData> symbols = {
  'audio': Icons.music_note_outlined,
  'book': Icons.menu_book_outlined,
  'controller': Icons.sports_esports_outlined,
  'document': Icons.description_outlined,
  'film': Icons.theaters_outlined,
  'folder': Icons.folder_outlined,
  'image': Icons.image_outlined,
  'map': Icons.map_outlined,
  'network': Icons.lan_outlined,
  'pages': Icons.auto_stories_outlined,
  'stream': Icons.sensors_outlined,
  'table': Icons.table_rows_outlined,
  'text': Icons.notes_outlined,
  'video': Icons.videocam_outlined,
};

/// An item's icon: its picture when it has one, else its symbol, else the generic icon.
class ItemIcon extends StatelessWidget {
  const ItemIcon({super.key, required this.icon, this.size = 48, this.headers = const {}});

  final IconRef icon;
  final double size;

  /// What opens the picture's address on the node.
  final Map<String, String> headers;

  @override
  Widget build(BuildContext context) {
    final generic = Icon(Icons.insert_drive_file_outlined, key: genericIconKey, size: size);
    final art = icon.artUrl;
    if (art != null && art.isNotEmpty) {
      return Image.network(art, headers: headers, fit: BoxFit.cover, errorBuilder: (_, _, _) => _symbol() ?? generic);
    }
    return _symbol() ?? generic;
  }

  Widget? _symbol() {
    final data = symbols[icon.symbol];
    return data == null ? null : Icon(data, size: size);
  }
}
