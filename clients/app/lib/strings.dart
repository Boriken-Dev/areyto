import 'dart:math' show max;

import 'package:caney/shell.dart' show ShellWords;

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
  String get mapPlacesFailed => 'The places here could not be read. Move the map to try again.';
  String get mapPlaceFailed => 'What is at that place could not be read. Tap it to try again.';
  String get mapHere => 'Here';
  String mapItemsHere(int count) => count == 1 ? '1 item here' : '$count items here';
  String mapCredit(String credit) => '$credit: open its copyright page';

  // Sign-in.
  String get node => 'Node address';
  String get connect => 'Continue';
  String get changeNode => 'Change node';
  String get passwordOrKey => 'Password or key';
  String get passwordTab => 'Password';
  String get keyRefused => 'This node does not accept that key.';
  String get certificateRequired =>
      'A certificate is needed to sign in from here, and none was sent. '
      'Choose one in your browser or system, then try again.';
  String get certificateNotEnrolled =>
      'This certificate is not set up for any account. Ask somebody with the rights to add it to your account, '
      'or sign in another way and add it yourself.';
  String get nodeNewer =>
      'This node is newer than the app, and the app cannot sign in to it. Update the app, or reload this page, then '
      'try again.';
  String get noSignIn => 'No sign-in was found at this address.';
  String get signInLapsed => 'Your sign-in has ended. Sign in again.';
  String unreachable(String why) => 'The node cannot be reached: $why';
  String get signOut => 'Sign out';
  String get signingOut => 'Signing out…';
  String get signOutNotDone => 'The sign-out did not go through: this browser is still signed in.';
  String get signOutElsewhere =>
      'This browser is still signed in, and it cannot be signed out from this address. Open the node at its own '
      'address and sign out there.';
  String get signOutEverywhere => 'Sign out everywhere';
  String get signOutEverywhereAsk =>
      'This ends every sign-in of your account, on every device and in every browser, this one too. Keys stay.';
  String get nodeUnreachable => 'The node cannot be reached just now.';
  String get tryAgain => 'Try again';

  // The account's menu and the devices it is signed in on.
  String account(String? name) => name == null ? 'Account' : 'Account: $name';
  String signedInAs(String? name) => name == null ? 'Signed in' : 'Signed in as $name';
  String get devices => 'Signed-in devices';
  String get thisDevice => 'This device';
  String get unnamedDevice => 'A device that does not say what it is';
  String signedInBy(String by) => switch (by) {
    'password' => 'With a password',
    'certificate' => 'With a certificate',
    _ => 'By $by',
  };
  String lastUsed(String when, String? from) => 'Last used $when${from == null ? '' : ' from $from'}';
  String madeAt(String when, String? from) => 'Signed in $when${from == null ? '' : ' from $from'}';
  String endsAt(String when) => 'Ends $when unless used';
  String signOutOf(String device) => 'Sign out $device';
  String get signOutOthers => 'Sign out all others';
  String signOutOthersAsk(int others) => others == 1
      ? 'This ends the sign-in of the other device. This one stays signed in.'
      : 'This ends the sign-in of the $others other devices. This one stays signed in.';
  String get onlyThisDevice => 'No other device is signed in.';
  String get noDevices => 'No device is signed in to this account.';
  String get signOutFailed => 'That device could not be signed out just now.';

  // Settings, the person's own and the server's.
  String get settings => 'Settings';
  String get thisServer => 'This server';
  String get you => 'You';
  String get whatYouMayDo => 'What you may do';
  String get mayNothing => 'Nothing yet.';
  String get changePassword => 'Change password';
  String get presentPassword => 'Password now';
  String get yourPasswordChanged => 'Your password is changed. Your other sign-ins ended.';
  String get passwordInDirectory => 'It is kept in the directory. Change it there.';
  String get certificates => 'Your certificates';
  String get noCertificates => 'No certificate signs you in.';
  String get certificatePresented => 'This browser sent it just now';
  String get removeCertificate => 'Remove certificate';
  String get removeCertificateAsk => 'Remove this certificate?';
  String get removeCertificateBody => 'It no longer signs you in, and sign-ins made with it end.';
  String get onlyManagers => 'Only someone who may manage this server can open its settings.';
  String get goHome => 'Go home';
  String get chooseSection => 'Choose what to set up.';
  String get formsNotLoaded => 'The settings forms could not be loaded.';
  String get couldNotRead => 'This could not be read from the server just now.';
  String get extensions => 'Extensions';
  String get chooseExtension => 'Choose an extension.';
  String get noExtensions => 'No extension is loaded.';
  String get turnedOn => 'On';
  String get turnedOff => 'Off';
  String get cannotRunHere => 'Cannot run on this server';
  String get noSettings => 'It has nothing to set.';
  String get setPerFolder => 'Each folder has its own settings. Change them under Libraries.';
  String extensionKind(String kind) => switch (kind) {
    'areyto_source' => 'Reads files',
    'areyto_content_type' => 'Kinds of item',
    'areyto_metadata' => 'Descriptions and pictures',
    'areyto_enricher' => 'Extra details',
    'areyto_geocoder' => 'Place names',
    'areyto_play_target' => 'Plays elsewhere',
    'areyto_converter' || 'cibucan_converter' => 'Converts files',
    'areyto_output' => 'Sends files',
    'areyto_tiles' => 'Maps',
    'areyto_vocabulary' => 'Word lists',
    'cibucan_outlet' => 'Devices to play on',
    'cibucan_receivers' => 'Finds devices',
    _ => kind,
  };
  String get addAccount => 'Add person';
  String get chooseAccount => 'Choose a person.';
  String get accountName => 'Name';
  String get signsInWith => 'Signs in with';
  String get password => 'Password';
  String get keyWord => 'Key';
  String accountKind(String kind) => switch (kind) {
    'password' => 'Signs in with a password',
    'key' => 'Signs in with a key',
    'directory' => 'From the directory',
    _ => kind,
  };
  String get accountOff => 'Turned off';
  String get groups => 'Groups';
  String get noGroups => 'In no group.';
  String get groupsHint => 'Separated by commas or spaces';
  String get changeGroups => 'Change groups';
  String get newPassword => 'New password';
  String get passwordChanged => 'The password is changed. Their sign-ins ended.';
  String get newKey => 'New key';
  String get newKeyAsk => 'Make a new key? The old one stops working.';
  String get keyMade => 'The key';
  String get keyShownOnce => 'Copy it now. It is not shown again.';
  String get copy => 'Copy';
  String get done => 'Done';
  String get endSignIns => 'Sign out everywhere';
  String endSignInsAsk(String name) => 'Sign $name out everywhere?';
  String get signInsEnded => 'Signed out everywhere.';
  String get turnOn => 'Turn on';
  String get turnOff => 'Turn off';
  String get removeAccount => 'Remove person';
  String removeAccountAsk(String name) => 'Remove $name?';
  String get removeAccountBody => 'Their sign-ins end and their rights go with them.';
  String get whoMayDoWhat => 'Who may do what';
  String get rightsInFile => 'These rights are set in areyto.cfg. Change them there.';
  String get addRights => 'Give rights';
  String get changeRights => 'Change rights';
  String get rightsFor => 'For';
  String get aGroup => 'A group';
  String get aPerson => 'A person';
  String get everyone => 'Everyone signed in';
  String get groupName => 'Group';
  String removeRightsAsk(String who) => 'Remove the rights of $who?';
  String subject(String subject) => switch (subject.split(':')) {
    ['group', ...final name] => 'Group ${name.join(':')}',
    ['account', ...final name] => name.join(':'),
    ['person', ...final id] => 'Person ${id.join(':')}',
    ['any'] => everyone,
    _ => subject,
  };
  String get server => 'Server';
  String get version => 'Version';
  String get running => 'Running for';
  String upFor(Duration d) => d.inDays > 0
      ? '${d.inDays} d ${d.inHours % 24} h'
      : d.inHours > 0
      ? '${d.inHours} h ${d.inMinutes % 60} min'
      : '${d.inMinutes} min';
  String get nodes => 'Nodes';
  String get answering => 'Answering now';
  String get leads => 'Runs the scheduled work';
  String seen(String when) => 'Last checked in $when';
  String get catalog => 'Catalog';
  String catalogKind(String kind) => switch (kind) {
    'sqlite' => 'SQLite',
    'postgres' => 'PostgreSQL',
    _ => kind,
  };
  String get catalogSize => 'Size';
  String get sizeUnknown => 'The server cannot tell.';
  String get jobs => 'Tasks';
  String get noJobs => 'No tasks.';
  String jobState(String state) => switch (state) {
    'queued' => 'Waiting to run',
    'waiting' => 'Waiting for another task',
    'running' => 'Running',
    'done' => 'Done',
    'failed' => 'Failed',
    'stale' => 'To be done again',
    'blocked' => 'Cannot run here',
    _ => state,
  };
  String get tryAllAgain => 'Try all again';
  String get disks => 'Free space';
  String freeOf(String free, String total) => '$free free of $total';
  String get readAgain => 'Refresh';
  String get configured => 'areyto.cfg';
  String changeInFile(String file) => 'Read from $file. Change it in that file, then restart the server.';
  String get noConfigFile => 'The server was started without a file: every setting is its default.';
  String get libraries => 'Libraries';
  String get addLibrary => 'Add library';
  String get noLibraries => 'No library yet. Add one to see its files here.';
  String get chooseLibrary => 'Choose a library.';
  String get libraryName => 'Name';
  String get nameNeeded => 'Give it a name.';
  String get add => 'Add';
  String get save => 'Save';
  String get saved => 'Saved';
  String get showAgain => 'Show again';
  String showAgainOf(String title) => 'Show $title again';
  String get nothingHidden => 'Nothing is hidden.';
  String get edit => 'Change';
  String get remove => 'Remove';
  String get noSourceKind => 'Nothing this server has loaded can read files.';
  String get readWith => 'Read with';
  String items(int n) => n == 1 ? '1 item' : '$n items';
  String get folders => 'Folders';
  String get noFolders => 'This library has no folder: nothing is in it.';
  String get addFolder => 'Add folder';
  String get changeFolder => 'Change folder';
  String get removeFolder => 'Remove folder';
  String removeFolderAsk(String folder) => 'Remove $folder?';
  String get removeFolderBody => 'Its items leave the library. The files stay where they are.';
  String get scans => 'Scans';
  String get scanNow => 'Scan now';
  String get wholeScan => 'Scan everything again';
  String get scanningNow => 'Scanning…';
  String get notScanned => 'Not scanned yet';
  String scanned(String when) => 'Scanned $when';
  String scanFailed(String when) => 'The scan $when did not finish';
  String scanCounts(int added, int changed, int unchanged, int gone) =>
      '$added new, $changed changed, $unchanged unchanged, $gone gone';
  String unrecognised(int n) => n == 1 ? '1 file was not recognised.' : '$n files were not recognised.';
  String jobsFailed(int n) => n == 1 ? '1 task failed.' : '$n tasks failed.';
  String andMore(int n) => 'And $n more.';
  String get missingFiles => 'Missing files';
  String missingFilesSay(int n) => n == 1
      ? 'The file of 1 item is gone, or no extension reads it any more. If its disk is only disconnected, connect it '
            'and scan again.'
      : 'The files of $n items are gone, or no extension reads them any more. If their disk is only disconnected, '
            'connect it and scan again.';
  String get clearMissing => 'Clear missing items';
  String clearMissingAsk(int n) => n == 1 ? 'Clear 1 missing item?' : 'Clear $n missing items?';
  String get clearMissingBody =>
      'They leave the catalog with their ratings, places and lists. A file that comes back later is a new item. '
      'No file is touched.';
  String get librarySettings => 'Name and settings';
  String get removeLibrary => 'Remove library';
  String removeLibraryAsk(String name) => 'Remove $name?';
  String removeLibraryBody(int count) =>
      'Its ${items(count)} ${count == 1 ? 'leaves' : 'leave'} the catalog. The files stay where they are.';
  String notRemoved(String why) => 'Not removed: $why';
  String notStarted(String why) => 'The scan did not start: $why';

  /// The titles of a library's own settings, by path.
  String? librarySetting(String path) => switch (path) {
    'name' => libraryName,
    'content_types' => 'Kinds of content (none for all)',
    'metadata' => 'Descriptions',
    'metadata.name' => 'Profile name',
    'metadata.order' => 'Where to look first',
    'metadata.auto_accept' => 'Accept a match without asking from (0 to 100)',
    'settings' => 'Scanning',
    'settings.write_metadata' => 'Write changes back to the files',
    'settings.scan_every_s' => 'Scan again every (seconds, 0 for never)',
    _ => null,
  };

  /// When [at] is, as people say it from [now]: "just now", "5 minutes ago", "yesterday", "in 29 days", and a date
  /// for one further than [farDays]. Days are counted on the calendar of [now]'s zone.
  String when(DateTime at, {required DateTime now, int farDays = 60}) {
    final at0 = now.isUtc ? at.toUtc() : at.toLocal();
    final gap = at0.difference(now);
    final past = gap.isNegative;
    final size = gap.abs();
    String said(int n, String unit) => past ? '$n $unit${n == 1 ? '' : 's'} ago' : 'in $n $unit${n == 1 ? '' : 's'}';
    if (size < const Duration(minutes: 1)) return past ? 'just now' : 'in a moment';
    if (size < const Duration(hours: 1)) return said(size.inMinutes, 'minute');
    if (size < const Duration(hours: 24)) return said(size.inHours, 'hour');
    // A day of 25 hours may leave a day's gap on one date: it is still a day.
    final days = max(
      1,
      DateTime.utc(at0.year, at0.month, at0.day).difference(DateTime.utc(now.year, now.month, now.day)).inDays.abs(),
    );
    if (days == 1) return past ? 'yesterday' : 'tomorrow';
    if (days <= farDays) return said(days, 'day');
    final month = _months[at0.month - 1];
    return at0.year == now.year ? 'on ${at0.day} $month' : 'on ${at0.day} $month ${at0.year}';
  }

  static const List<String> _months = [
    'Jan',
    'Feb',
    'Mar',
    'Apr',
    'May',
    'Jun',
    'Jul',
    'Aug',
    'Sep',
    'Oct',
    'Nov',
    'Dec',
  ];

  // Addresses.
  String get notHere => 'There is nothing here, or it is out of your view.';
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
  String get moreFailed => 'The next items did not load.';
  String rowFailed(String row) => '$row did not load.';

  // What could not be read, and why.
  String get didNotLoad => 'This did not load.';
  String get notReadAgain => 'This could not be read again.';
  String get nodeBusy => 'The node is busy just now.';
  String get nodeFailed => 'The node could not answer.';
  String get nodeRefused => 'The node did not accept what was asked.';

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
  String get fullScreen => 'Full screen';
  String get keepAwakeReason => 'A video is playing';
  String get leaveFullScreen => 'Leave full screen';
  String back10() => 'Back 10 seconds';
  String forward30() => 'Forward 30 seconds';
  String get sharperComing => 'A sharper picture is on its way';
  String get pictureFailed => 'This picture did not load.';
  String pictureNotDrawn(String? format) => '${fileKind(format)}: this picture cannot be shown here.';

  /// What a file of the media type [format] is called: `image/heic` is HEIC.
  String fileKind(String? format) => switch (format?.split(';').first.split('/').last.trim()) {
    null || '' => 'A file of an unknown kind',
    final kind => kind.replaceFirst('x-', '').replaceAll('-', ' ').toUpperCase(),
  };
  String get downloadFile => 'Download the file';
  String get fileNotGiven => 'The file could not be opened.';
  String get retry => 'Try again';

  // Playing an item converted, or as it is.
  String get playback => 'Playback';
  String get asItIs => 'As it is';
  String get asItIsHint => 'The item\'s own picture and sound, nothing converted';
  String get quality => 'Quality';
  String get automatic => 'Automatic';
  String playingNow(String size) => 'Now $size';
  String lines(int height) => '${height}p';
  String get soundTracks => 'Sound';
  String soundTrack(int n) => 'Sound $n';
  String channelCount(int n) => switch (n) {
    1 => 'Mono',
    2 => 'Stereo',
    6 => '5.1',
    8 => '7.1',
    _ => '$n channels',
  };
  String converting(List<String> changes, {bool asked = false}) =>
      '${_capital(changes.join(', '))}, ${asked ? 'as you asked' : 'as this browser does not play it as it is'}';
  String get playFailed => 'It could not be played here.';
  String get noPlaylistPlayer =>
      'This browser plays converted items only with hls.js, and this node\'s web app does not have it.';

  static String _capital(String text) => text.isEmpty ? text : text[0].toUpperCase() + text.substring(1);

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

/// What caney's own pieces say, where the app says it otherwise.
class AppShellWords extends ShellWords {
  const AppShellWords();

  @override
  String get partFailed => 'This view could not be loaded.';
  @override
  String get partUpdated => 'The node may have been updated since this page opened.';
  @override
  String get reloadPage => 'Reload the page';
}
