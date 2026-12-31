import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../player/companion.dart';
import '../player/desk.dart';
import 'start.dart';
import 'subtitles.dart';

/// What goes along with [item] as it plays: its subtitles.
Companion companionFor({
  required Item item,
  required AreytoApi api,
  required PlayerDesk desk,
  required ValueListenable<EdgeInsets> covered,
  required PlayStart start,
}) => Subtitles(item: item, api: api, desk: desk, covered: covered, start: start);
