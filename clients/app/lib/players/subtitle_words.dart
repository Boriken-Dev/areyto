/// The words of the subtitles' button and list.
class SubtitleWords {
  const SubtitleWords();

  String get title => 'Subtitles';
  String get off => 'Off';
  String get forced => 'Forced';
  String get hearing => 'For the hard of hearing';
  String get beside => 'File beside it';
  String get unknownLanguage => 'Unknown language';
  String get unreadable => 'These subtitles cannot be read.';
  String button(String on) => 'Choose subtitles. Now: $on';
}

const SubtitleWords subtitleWords = SubtitleWords();
