import 'package:flutter/foundation.dart';

/// The still pictures drawn here as their files are, most wanted first.
const List<String> _drawn = ['image/jpeg', 'image/png', 'image/webp', 'image/gif', 'image/bmp'];

/// Those a browser draws besides; the platforms' own decoders do not all have them.
const List<String> _browsers = ['image/avif'];

/// Those whose file may move, which a picture made of it does not.
const Set<String> _mayMove = {'image/gif', 'image/webp', 'image/apng', 'image/avif'};

/// The still pictures drawn here, as the node is asked for them.
String get drawnStills => [..._drawn, if (kIsWeb) ..._browsers].join(', ');

/// Whether a file of [format] is asked for as it is, since it may move.
bool mayMove(String? format) => _mayMove.contains(format?.toLowerCase());
