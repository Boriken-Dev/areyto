import 'package:flutter/foundation.dart';
import 'package:flutter/widgets.dart';

import '../api/api.dart';
import '../api/models.dart';
import '../layout_store.dart';
import '../player/companion.dart';
import '../player/control.dart';
import 'subtitles.dart';

/// What goes along with [item] as it plays: its subtitles.
Companion companionFor({
  required Item item,
  required AreytoApi api,
  required MediaControl control,
  required ValueListenable<EdgeInsets> covered,
  required LayoutStore layout,
}) => Subtitles(item: item, api: api, control: control, covered: covered, layout: layout);
