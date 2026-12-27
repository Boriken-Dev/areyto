import 'package:areyto_app/api/models.dart';
import 'package:areyto_app/language.dart';
import 'package:areyto_app/players/track_label.dart';
import 'package:flutter_test/flutter_test.dart';

MediaTrack sound({String? language, String? name, String? codec, int? channels}) =>
    MediaTrack(kind: MediaTrack.sound, language: language, name: name, codecName: codec, channels: channels);

void main() {
  test('tracks named by their channels alone are told apart by their language', () {
    String of(String language) =>
        trackLabel(sound(language: language, name: 'Surround 5.1', codec: 'Dolby Digital', channels: 6), 0);
    expect(of('eng'), 'English · Surround 5.1 · Dolby Digital');
    expect(of('jpn'), 'Japanese · Surround 5.1 · Dolby Digital');
  });

  test('a name that says the language is not said twice, and one that says more is kept', () {
    expect(trackLabel(sound(language: 'fre', name: 'French (Canada)', channels: 2), 0), 'French (Canada) · Stereo');
    expect(trackLabel(sound(language: 'en', name: 'Commentary', channels: 2), 0), 'English · Commentary · Stereo');
  });

  test('a track that says nothing of itself has its number', () {
    expect(trackLabel(sound(language: 'und'), 1), 'Sound 2');
    expect(trackLabel(sound(name: ' '), 0), 'Sound 1');
  });

  test('a language is named from either code, with its region, else by its code', () {
    expect([
      for (final c in ['de', 'deu', 'GER']) languageName(c),
    ], everyElement('German'));
    expect(languageName('pt-BR'), 'Portuguese (BR)');
    expect(languageName('qaa'), 'QAA');
    expect(languageName(null), isNull);
  });
}
