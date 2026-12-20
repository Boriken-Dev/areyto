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
}

/// The strings the app shows, English.
const AppStrings strings = AppStrings();
