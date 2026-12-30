import 'dart:async';
import 'dart:math' show max;
import 'dart:ui' as ui;

import 'package:flutter/foundation.dart';
import 'package:flutter/painting.dart';

import '../api/api.dart';

/// A picture read from the node, whose refusal comes to the listener as the [ApiRefusal] it is: anything else that
/// fails is a file that does not decode here.
@immutable
class NodePicture extends ImageProvider<NodePicture> {
  NodePicture(this.api, this.address, {required this.accept, required this.longest});

  final AreytoApi api;

  /// An address of the node's.
  final String address;

  /// The media types taken.
  final String accept;

  /// The longest side it is decoded at.
  final int longest;

  final Completer<void> _dropped = Completer<void>();

  /// Ends the request of one no longer wanted, and forgets it, so it is asked for again when it next is.
  void drop() {
    if (!_dropped.isCompleted) _dropped.complete();
    PaintingBinding.instance.imageCache.evict(this);
  }

  @override
  Future<NodePicture> obtainKey(ImageConfiguration configuration) => SynchronousFuture(this);

  @override
  ImageStreamCompleter loadImage(NodePicture key, ImageDecoderCallback decode) =>
      MultiFrameImageStreamCompleter(codec: key._codec(decode), scale: 1, debugLabel: address);

  Future<ui.Codec> _codec(ImageDecoderCallback decode) async {
    try {
      final bytes = await api.read(address, accept: accept, cancel: _dropped.future);
      return await decode(await ui.ImmutableBuffer.fromUint8List(bytes), getTargetSize: _size);
    } on Object {
      // One that failed is not kept, or it would fail again when it is asked for again.
      scheduleMicrotask(() => PaintingBinding.instance.imageCache.evict(this));
      rethrow;
    }
  }

  ui.TargetImageSize _size(int width, int height) {
    if (max(width, height) <= longest) return const ui.TargetImageSize();
    return width > height ? ui.TargetImageSize(width: longest) : ui.TargetImageSize(height: longest);
  }

  @override
  bool operator ==(Object other) =>
      other is NodePicture && other.api == api && other.address == address && other.longest == longest;

  @override
  int get hashCode => Object.hash(api, address, longest);
}
