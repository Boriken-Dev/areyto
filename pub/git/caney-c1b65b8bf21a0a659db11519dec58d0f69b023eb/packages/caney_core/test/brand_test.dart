import 'dart:io';

import 'package:caney_core/caney_core.dart';
import 'package:test/test.dart';

const _own = AppBrand(
  name: 'Acme Studio',
  shortName: 'Acme',
  accent: '#9A5B1E',
  accentOnDark: 0xD9A066,
);

Future<String> _built(List<String> definitions) async {
  final ran = await Process.run(Platform.resolvedExecutable, [
    'run',
    for (final definition in definitions) '--define=$definition',
    'test/brand_of_build.dart',
  ]);
  expect(ran.exitCode, 0, reason: '${ran.stderr}');
  return (ran.stdout as String).trim().split('\n').last;
}

void main() {
  test('takes colours as #RRGGBB or integers, and gives them opaque', () {
    expect(_own.accent, 0xFF9A5B1E);
    expect(_own.accentOnDark, 0xFFD9A066);
  });

  test('has its name where no short one is given, one accent for both', () {
    const brand = AppBrand(name: 'Acme Studio', accent: '#112233');
    expect(brand.shortName, 'Acme Studio');
    expect(brand.accentOnDark, 0xFF112233);
    expect(const AppBrand(name: 'x').accent, isNull);
  });

  test('refuses what is not a colour', () {
    expect(
      () => const AppBrand(name: 'x', accent: 'red').accent,
      throwsArgumentError,
    );
    expect(
      () => const AppBrand(name: 'x', accent: 1.5).accent,
      throwsArgumentError,
    );
  });

  test('of a build with no definitions is the one given', () async {
    expect(await _built([]), 'Acme Studio|Acme|ff9a5b1e|ffd9a066|mark');
  });

  test('of a build takes its definitions', () async {
    expect(
      await _built(['BRAND_NAME=Other Thing', 'BRAND_ACCENT=#010203']),
      'Other Thing|Other Thing|ff010203|ff010203|mark',
    );
    expect(
      await _built(['BRAND_SHORT_NAME=O', 'BRAND_ACCENT_ON_DARK=#040506']),
      'Acme Studio|O|ff9a5b1e|ff040506|mark',
    );
    expect(
      await _built(['BRAND_ACCENT=nonsense']),
      'Acme Studio|Acme|ff9a5b1e|ffd9a066|mark',
    );
  }, timeout: const Timeout(Duration(minutes: 3)));
}
