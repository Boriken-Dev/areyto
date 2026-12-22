import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

void main() {
  test('the page is laid out at the width of the device', () {
    final page = File('web/index.html').readAsStringSync();
    final viewport = RegExp(r'<meta name="viewport" content="([^"]*)">').firstMatch(page)?.group(1);
    expect(viewport, isNotNull, reason: 'the engine adds no viewport tag in multi-view mode');
    expect(viewport, contains('width=device-width'));
  });
}
