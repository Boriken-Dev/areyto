/// Every word the app itself shows. What items, facets and targets are called comes from the node's descriptions.
class AppStrings {
  const AppStrings();

  String get appName => 'areyto';
  String get everything => 'Everything';
  String get search => 'Search';
  String get filters => 'Filters';
  String get clearFilters => 'Clear';

  // The views a set can be seen in.
  String get viewCard => 'Cards';
  String get viewList => 'List';
  String get viewMap => 'Map';
  String get viewTimeline => 'Timeline';
  String get viewGraph => 'Graph';

  String viewName(String view) => switch (view) {
    'card' => viewCard,
    'list' => viewList,
    'map' => viewMap,
    'timeline' => viewTimeline,
    'graph' => viewGraph,
    _ => view,
  };

  String get title => 'Title';
  String get untitled => 'Untitled';
  String get empty => 'Nothing here yet.';
  String get loading => 'Loading';
  String itemsShown(int shown, int total) => shown == total ? '$total' : '$shown of $total';
  String moreOf(int hidden) => 'Show $hidden more';
  String get zoomOut => 'Zoom out';
  String get mapNoTiles => 'No map here: the node has no tile set. The places are drawn on a plain background.';
  String get mapTilesFailed => 'The map could not be loaded. The places are drawn on a plain background.';
  String mapCredit(String credit) => '$credit: open its copyright page';

  // Sign-in.
  String get node => 'Node address';
  String get connect => 'Continue';
  String get passwordMethod => 'Password';
  String get passwordOrKey => 'Password or key';
  String get passwordRefused => 'That name and password are not accepted here.';
  String get keyRefused => 'This node does not accept that key.';
  String get signInLapsed => 'Your sign-in has ended. Sign in again.';
  String unreachable(String why) => 'The node cannot be reached: $why';
  String get signOut => 'Sign out';
  String get signOutEverywhere => 'Sign out everywhere';
  String get signOutEverywhereAsk =>
      'This ends every sign-in of your account, on every device and in every browser, this one too. Keys stay.';
  String get nodeUnreachable => 'The node cannot be reached just now.';
  String get tryAgain => 'Try again';

  // Addresses.
  String get notHere => 'There is nothing here, or it is out of your view.';
  String get goHome => 'Go home';
  String titled(String page) => '$page · $appName';
  String searchTitled(String text) => text.isEmpty ? search : '$search: $text';

  // Playing.
  String get play => 'Play';
  String get noTarget => 'No way to play this here';
  String get close => 'Close';
  String get next => 'Next';
  String get previous => 'Previous';
  String get live => 'Live';
  String get goLive => 'Go live';
  String get playAll => 'Play all';
  String get fit => 'Fit';
  String pageOf(int page, int count) => '$page / $count';
  String get followClock => 'Follow';
  String get needsConversion => 'Converted first';
  String needs(List<String> needs) => 'Needs: ${needs.join(', ')}';
  String get resume => 'Resume';
  String get more => 'More';
  String get moreWays => 'More ways to play';

  // The home and the library.
  String get home => 'Home';
  String get continueRow => 'Continue';
  String get seeAll => 'See all';
  String get searchHint => 'Search everything';
  String get noResults => 'Nothing matches.';
  String get sortAndFilter => 'Sort and filter';
  String get sort => 'Sort';
  String get sortNode => 'Default';
  String get sortTitle => 'Title';
  String sortBy(String what, {required bool ascending}) => ascending ? '$what, ascending' : '$what, descending';
  String get view => 'View';
  String get showFilters => 'Show sort and filters';
  String get hideFilters => 'Hide sort and filters';
  String get expandRail => 'Show names';
  String get collapseRail => 'Icons only';
  String get moreFailed => 'The next items did not load. Scroll to try again.';
  String rowFailed(String row) => '$row did not load.';

  // An item's page.
  String get chapters => 'Chapters';
  String get parts => 'Parts';
  String get details => 'Details';

  // What an item's file is made of.
  String get mediaInfo => 'Media info';
  String get mediaSource => 'Source';
  String get mediaVideo => 'Video';
  String get mediaAudio => 'Audio';
  String get mediaSubtitles => 'Subtitles';
  String get mediaLibrary => 'Library';
  String get mediaFile => 'File';
  String get mediaFolder => 'Folder';
  String get mediaContainer => 'Container';
  String get mediaSize => 'Size';
  String get mediaModified => 'Modified';
  String get mediaBitRate => 'Bit rate';
  String get mediaPages => 'Pages';
  String get mediaDimensions => 'Dimensions';
  String get mediaDefault => 'Default';
  String get mediaForced => 'Forced';
  String get mediaExternal => 'External';
  String get mediaInterlaced => 'Interlaced';
  String mediaBadges(List<String> badges) => 'Media: ${badges.join(', ')}';
  String mediaTrack(String kind, int n) => '$kind track $n';
  String get makeEntry => 'Make an entry';
  String get entryName => 'Name';
  String get firstChapter => 'From';
  String get lastChapter => 'To';
  String get create => 'Create';
  String get cancel => 'Cancel';
  String entryMade(String name) => '"$name" made';
  String get notAllowed => 'You may not do that here.';

  // Hiding.
  String get hideForMe => 'Hide for me';
  String get hideForEveryone => 'Hide for everyone';
  String get showForMe => 'Show again for me';
  String get showForEveryone => 'Show again for everyone';
  String get hiddenForMe => 'Hidden for you';
  String get hiddenForEveryone => 'Hidden for everyone';
  String get shownForMe => 'Shown again for you';
  String get shownForEveryone => 'Shown again for everyone';
  String get hiddenMark => 'Hidden';
  String get showHidden => 'Show hidden';
  String get undo => 'Undo';
  String get itemMenu => 'More for this item';
  String chapterNumber(int n) => 'Chapter $n';
  String get setByPerson => 'set by a person';
  String showAll(int count) => 'Show all $count';
  String get showFewer => 'Show fewer';
  String partsCount(int n) => n == 1 ? '1 part' : '$n parts';
  String get people => 'People';
  String creditRole(String role) =>
      role.isEmpty ? '' : '${role[0].toUpperCase()}${role.substring(1).replaceAll('_', ' ')}';
  String get isThis => 'Is this it?';
  String foundBy(String provider) => 'Found by $provider. Pick the one this is.';
  String sure(int confidence) => '$confidence% sure';
  // In words, not a star: a glyph the bundled fonts lack is fetched from elsewhere, which the node refuses.
  String rated(String rating) => 'rated $rating/10';
  String get noneOfThese => 'None of these';
  String get searchAgain => 'Search again';
  String get matchChosen => 'Saved';
  String get matchAgain => 'Searching again';
  String matchedAs(String provider, String title, int? year) =>
      'Matched by $provider as $title${year == null ? '' : ' ($year)'}';
  String matchDeclined(String provider) => 'Not matched by $provider: a person said none of its results';
  String matchSearching(String provider) => 'Searching $provider';

  // The player.
  String get pause => 'Pause';
  String get back => 'Back';
  String back10() => 'Back 10 seconds';
  String forward30() => 'Forward 30 seconds';
  String get pictureFailed => 'This picture did not load.';
  String get retry => 'Try again';
  String get partFailed => 'This view could not be loaded. The node may have been updated since this page opened.';
  String get reload => 'Reload the page';

  // Why an item does not play here, after what it is.
  String cannotPlay(String what, String why) => '$what: $why';
  String get noFormat => 'its format is not known, so nothing here plays it';
  String noPlayer(String format) => 'this browser has no player for $format';
  String get noPages => 'its pages are not drawn here yet';
  String get nothingInside => 'it holds nothing yet';
  String noViewer(String format) => 'nothing here shows $format';
}

/// The strings the app shows, English.
const AppStrings strings = AppStrings();
