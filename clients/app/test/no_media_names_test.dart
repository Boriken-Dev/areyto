import 'dart:io';

import 'package:flutter_test/flutter_test.dart';

/// The app knows no type of content: what an item is comes from the node. These words name types, so none may
/// appear in the app's own code.
const List<String> mediaNames = ['movie', 'episode', 'album', 'photo', 'pcap', 'comic'];

/// Nor does it know where metadata comes from: the node names its providers.
const List<String> serviceNames = ['emby', 'jellyfin', 'tmdb', 'themoviedb', 'tvdb', 'imdb', 'musicbrainz'];

/// The files under [root] naming one of [names], case ignored, as `path: word` lines.
List<String> naming(Directory root, List<String> names) {
  final hits = <String>[];
  for (final entity in root.listSync(recursive: true)) {
    if (entity is! File || !entity.path.endsWith('.dart')) continue;
    final text = entity.readAsStringSync().toLowerCase();
    for (final name in names) {
      if (text.contains(name)) hits.add('${entity.path}: $name');
    }
  }
  return hits;
}

void main() {
  test('lib/ names no type of content', () {
    expect(naming(Directory('lib'), mediaNames), isEmpty);
  });

  test('lib/ names no service metadata comes from', () {
    expect(naming(Directory('lib'), serviceNames), isEmpty);
  });

  test('the check sees a name where one is written', () {
    final dir = Directory.systemTemp.createTempSync('areyto_names');
    addTearDown(() => dir.deleteSync(recursive: true));
    File('${dir.path}/a.dart').writeAsStringSync('// a Photo of it\n');
    expect(naming(dir, mediaNames), ['${dir.path}${Platform.pathSeparator}a.dart: photo']);
  });
}
