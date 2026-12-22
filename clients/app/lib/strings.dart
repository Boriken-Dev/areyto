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

  // An item's page.
  String get chapters => 'Chapters';
  String get parts => 'Parts';
  String get details => 'Details';
  String get makeEntry => 'Make an entry';
  String get entryName => 'Name';
  String get firstChapter => 'From';
  String get lastChapter => 'To';
  String get create => 'Create';
  String get cancel => 'Cancel';
  String entryMade(String name) => '"$name" made';
  String get notAllowed => 'You may not do that here.';
  String chapterNumber(int n) => 'Chapter $n';
  String get setByPerson => 'set by a person';
  String showAll(int count) => 'Show all $count';
  String get showFewer => 'Show fewer';
  String partsCount(int n) => n == 1 ? '1 part' : '$n parts';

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
