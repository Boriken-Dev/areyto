import 'package:caney/windows.dart';
import 'package:flutter_web_plugins/url_strategy.dart';

import 'app.dart';

void main() {
  // Addresses are paths (`/item/…`) under the page's base, which the node sets to where it mounts the app.
  usePathUrlStrategy();
  WindowsHost.run(const AreytoApp());
}
