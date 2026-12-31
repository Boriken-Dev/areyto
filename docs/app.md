# The app

`clients/app` is the Flutter client of one node. It signs in, shows the catalog by section and plays what a target can
take. It reads only its node's API, in Guatiao's wire encoding, and knows no type of content: every word for an item,
a facet or a target comes from the node.

It is drawn for a phone first, and dark, so the items' pictures carry the screen. The frame follows the window's
width: below 600 logical pixels a bottom bar under a see-through top bar, to 840 a rail, beyond that an extended rail.
Search is one tap away from every section and every item's page. Touch targets are at least 48 pixels, and while a
page loads it shows placeholders shaped like its cards.

## Signing in

The app asks for the node's address (where it was not served by a node), then offers every sign-in method the node
allows from where the caller is (`GET /api/v1/sign-in`, in the node's order): a name and password (`POST
/api/v1/sign-in`) or a client certificate the browser or system presents (`POST /api/v1/sign-in/certificate`). When a
certificate is the only method offered and none was sent, the screen says so with a way to try again. A refusal is said
in words, and a wait the node names counts down. A node newer than the app, which answers a kind it does not
know, is said to be newer: update the app, then try again. Anything else at the address is said to have no sign-in. In a browser the node keeps either sign-in as its cookie (`?cookie=true`: `__Host-areyto`,
which no script reads), so the page holds no token, and opening it again asks the node who it is first (`GET
/api/v1/account`): signed in, it goes straight to the page asked for; signed in by nobody, to the sign-in and then to
that page. A node with no `[server] public_url` sets no cookie: there, and off the web, the sign-in is a token kept in
memory and sent with every request. A sign-in lasts as `[access] sign_in_s` and `sign_in_idle_s` say (12 hours by
default; a node may keep one for as long as it is used), and each time the app asks who it is the node renews the
cookie. When the app's own count of the sign-in runs out it asks the node first, since another tab may have kept it
going, and only a refusal asks for sign-in again; a node that cannot be reached is said to be so, with Try again, and
nobody is signed out. Where the address was typed in, Change node goes back to it, there and on the sign-in; a page its
node served offers no other.

One account button (its name read out as "Account: ana") opens a menu: the name signed in, Settings, Sign out
and Sign out everywhere. Signing out ends the sign-in on the node and takes the cookie back, and every other tab asks
for sign-in at its next request. Where the browser holds the sign-in, the sign-in screen comes only once the node has
ended it: a node that refuses, does not answer in ten seconds or cannot be reached leaves a page that says that this
browser is still signed in, with Try again. Sign out everywhere, asked once more, ends every sign-in of the account, wherever it
was made (`POST /api/v1/sign-out?everywhere=true`). Signed-in devices, in Settings (`/settings/devices`), lists where
the account is signed in (`GET /api/v1/account/sessions`): this device first and marked, the others latest used first, each with how
it signed in, when and from where it was last used and when it ends unused, as people say times ("5 minutes ago", "in
29 days"). Sign out beside one ends it alone; Sign out all others, asked once more, ends every one but this.
A key made with `areyto key` (it starts `ck_`) can be typed in the password field instead, with any name; it is always
a bearer in memory, and signs in until it is removed.

The screen's fields are caney's, in one autofill group, so the browser and a password manager see a username and a
current password in one form. Flutter's web engine at the pinned commit gives a size to the focused field's input alone
(the other is 0×0), so a manager that fills only inputs it can see leaves that one blank; and when the window gets the
focus back after a fill made while it was elsewhere (a manager's pop-up has it), it puts a new, empty input in place of
the focused one. An engine with flutter/flutter#190126 gives every input of the group a size, each the element at its
own centre, and keeps both values: build the web app with one for a password manager to fill it.

## Addresses

Every page has its own address under where the node mounts the app: `/` the home, `/all` everything,
`/library/<id>` a library, `/item/<ref>` an item, `/item/<ref>/play` the item playing, `/search?q=…` the search. What a
list shows is in its query (`view`, one `f` per filter, `sort`, `hidden=1`, `q`), so a link or a reload shows the same
list; an item's ref carries any character of its id. Opening a page adds a history entry and back returns to where the
list was scrolled; choosing a filter or typing in the search adds none. A reload stays on the page, and the tab's title
names it. An address to nothing, or to an item gone or out of view, says so with a way home. A middle click, or a click
with Ctrl or Cmd, on a card or a row opens the item in a new tab. The page draws its cards itself, so the browser sees no
link in them: there is no "Open link in new tab" on a right click, no address shown on hovering, and no dragging a card
to the tab bar. No address holds a credential.

## Settings

Everybody signed in has Settings in the account's menu, at `/settings`: their own sections first, then, for someone
with the `manage` right, the server's under a heading of their own. Without that right the server's sections are not
listed, and their addresses say why. A wide window shows the sections beside the one chosen, a narrow one the list and
then the page.

**You** (`/settings/you`) says your name, your groups and what you may do. An account with a password kept by the server
changes it there, giving the present one; your other sign-ins end. An account that signs in with a key makes a new one,
shown once, and the old one stops working. For an account of the directory the password is changed in the directory.
Where the server takes certificates, the ones pinned to you are listed and can be removed.

**Playback** (`/settings/playback`) is what an item starts with, on every device you sign in on: the language of sound
and of subtitles you prefer, and whether subtitles show always, only when the sound is in another language than the one
you read (your subtitle language, else your sound language), or never. With nothing set, an item plays its own default
sound, and only the forced subtitles of that language show.

**Hidden** (`/settings/hidden`) lists what you hid for yourself, each with Show again. What is under a hidden folder or
series is not listed one by one: it comes back with it.

### The server's

**Libraries** (`/settings/libraries`) lists each library with how many items it has and how its last scan went. Add
library asks its name and where its files are, then scans it. A library's page (`/settings/libraries/<id>`) has its
folders (added, changed and removed there), Scan now and Scan everything again, what the last scan reported, the items
whose files are gone with Clear missing items, its name and settings, and Remove library, which says first how many
items go; the files stay.

**Extensions** (`/settings/extensions`) lists what the server has loaded, each with what it is for and whether it is on.
An extension's page (`/settings/extensions/<id>`) says why when it is not, and has its own settings.

**People** (`/settings/people`) lists the accounts with their groups and whether each signs in here with a password or a
key, or in the directory. Add a person with a password or a key (the key is shown once). A person's page
(`/settings/people/<name>`) changes their groups, password or key, signs them out everywhere, turns them off and on, or
removes them. Under the list, who may do what: the rights of each group and person, or as `areyto.cfg` sets them, read
only. Nobody can take away their own last way to `manage`.

**Server** (`/settings/server`) says the version and how long it has run, the nodes and which runs the scheduled work,
the catalog's kind, version and size, how many tasks are in each state and why those that failed did, with Try again,
the free space where it writes, and what `areyto.cfg` says, secrets hidden, to be changed in that file.

The forms are drawn from the schemas the node answers, so what an extension asks for needs nothing in the app. A secret
is shown as set, never its value, and stays as it was unless typed again. What the node refuses is said at its field.

## Home

The home opens on one item's picture edge to edge (one with a backdrop when any has one), its title, Play and More.
Under it, rows scroll sideways, part of the next card showing: first what the person began and has not finished, the
latest played first, then each library's first items at the top of the catalog (a stack, a series or an album, not
each of their members) with a way to see the whole library.

Each row is asked for on its own and drawn as it comes: a row still on its way is a box of its size, so nothing below
it moves when it arrives, and a row that failed says so with Retry while the others stand. The row of what was begun
is the node's answer to `state:going`, latest played first, however long ago the rest of the catalog was added. Coming
back to the home or a library shows at once what was there, where it was scrolled to, and then reads it again; a page
left stops waiting for what it asked.

## Pictures

An item's `art` says which pictures the node has of it: a poster, a cover, a backdrop, a thumbnail. A card asks for the
one its shape wants (a poster or cover when tall, a still or backdrop when wide), the hero and an item's page for a
backdrop, at one of a few sizes so the node's cache and the app's hold few copies; the request carries the session's
credentials like any other. An item with no picture is a card tinted by its kind with its symbol.
A browser keeps a picture a day and asks again whether it changed before using it after that.

## Sections and views

Each library is a section, after the home and one for everything. A section shows its items in one of the views the
node's answer says apply: cards and a list always, a map when an item or entity has a place, a timeline when one has
a time, a graph when relations exist. The view chosen is kept per section.

With no search and no filter, a section lists the top of the catalog: a container stands for its members. Searching or
filtering looks at every item. The node answers at most 100 items a page; the next page loads as the view nears its
end.

- **Cards** take the shape their item kind names: tall (2:3), wide (16:9), square or portrait (3:4). A bar under the
  picture shows how far the person is through it: their time over its length, or the page reached over its pages.
- **List** columns are the facets the item kind lists, titled as its content type names them; a column header sorts.
- **Map** draws the node's clusters for the box in view and the traffic between placed hosts as lines weighted by
  bytes, over the node's first tile set: OpenStreetMap's map unless the owner set up another or turned it off (see
  [Deploying](deploying.md#the-map-and-its-tiles)). The tiles are dimmed to sit in the dark theme; the clusters and
  lines keep their colours. The set's credit stays readable on a plate of its own, a link to its copyright page when
  the set names one. A tile that fails leaves its place empty and is asked again at the next move; with no tile set,
  or none of its tiles answering, a line over the map says so. The first view fits the items' places. A place with one
  item opens it; one with more shows them in a panel, beside a wide map and under a narrow one, and the map stays where
  it is. When the node does not answer, the places drawn stay and are asked for again.
- **Timeline** draws the node's histogram by year; a bar opens to its months, a month to its days.
- **Graph** lays the entities out by their relations, the most connected first, a few hundred at a time.

The result's facet counts are filters, with the sort order, behind one button: a sheet on a narrow window, a panel
beside a wide one that the button shows and hides (hidden at first). A hierarchical facet is a tree, and picking a
value matches the values under it too. The page can be in the default order, by title, or by a facet its kinds list
as a column. On a wide window the rail's names can be folded away to its icons. These layout choices are kept in the
browser's local storage, so they outlast a reload; nothing else is kept there, and never a credential.

## Hiding

An item's menu (the button on its page; a long press, a right click, the menu key or Shift+F10 on a card or a row)
hides it for the person, or shows it again; a person who may change metadata can also hide it for everyone. A notice
says what was done, with Undo. Hiding a container or a whole hides everything under it. "Show hidden", at the foot of
the filters, lists hidden items too, each marked hidden.

## An item's page

An item's page shows its backdrop behind its title, its poster, its year, its length or count of pages and the facts
its kind shows first, the overview, then Play (Resume when begun). Its chapters are a strip of cards to jump to, each
with its own picture where the node makes one, its parts (tracks, episodes, issues) a list, and every facet value is listed with where it came from. "Make an entry" picks
the first and last of a run of chapters and a name, and makes the person an entry spanning them.

Its facts include the audience's rating and the age rating when its metadata gives them, and the people its metadata
names (cast with whom they played, directors, writers) are a strip under the overview. An item with no backdrop of its
own shows its container's: an episode its series'. When a lookup found several things the item may be and none sure
enough, "Is this it?" shows them with their year and picture; a person who may change metadata picks one, or says
none of these. A match already made says so at the foot of the page, with a search again. What a service's terms ask
to be shown with what it says is at the foot too.

A container's page shows its members as cards, and its Play starts the first member not finished (else the first). A
container of pictures opens straight to their grid. When nothing here can play an item, its page says what it is and
why in one line, and has no Play.

### Media info

Under the title, short badges say what the file is (`1080p · H.264 · DTS 7.1`, `FLAC Stereo · 24-bit 96 kHz`,
`CBZ · 24 pages`). Media info, after the details, shows the source (library, file, its folder to those who may edit or
manage, container, size, modified, bit rate), then a line for each video track (codec, size, profile and level, frame
rate, bit depth, HDR), each audio track (language, codec, channels, sample rate, default) and each subtitle (language,
format, forced, default); a book's or comic's pages, a picture's size. All of it comes from the node, which names every
codec; the groups sit side by side on a wide screen and one under another on a phone, each reached with Tab and read
whole by a screen reader.

## Playing

Play opens the item over the whole window. In a browser the app's own controls drive the media element: play and
pause, back 10 and forward 30 seconds, a scrubber with each chapter's start marked on it, and the list of chapters
with their pictures; the full screen button, which on an iPhone gives the picture the screen;
a tap in the middle hides and shows them, and they hide by themselves only over a moving picture. A picture opens in
the still view with the next and previous of the set it was opened from.

A picture is asked of the node at the size of the window in pixels, rounded up to a step of 256 so the node keeps few
sizes, in a format the browser draws: a photo of 7 MB comes as a few hundred kilobytes, and a camera's raw, a TIFF or a
HEIC as a JPEG. Zooming in asks for the next larger one, up to the picture's own size, and the one shown stays until it
comes. Until the first one is there the item's small picture stands in its place, at the size the list had already read,
with a small ring that says a sharper one is on its way. When the node has nothing the browser draws (a raw with no
picture inside, a HEIC where no converter is installed) the page says which kind of file it is and why, and offers the
file. A retry is there only for what may pass: a node that was busy or not reached.

A film or a sound the browser cannot play as it is plays all the same when the node can convert it: the app tells the
node which formats and codecs the browser says it plays, and takes the first of the node's answers it can play, going
on to the next when one fails. A line under the controls says what is being converted ("sound converted from AC-3 to
AAC"). The player's menu has the sound tracks, the quality and "As it is", which asks for the file untouched. An
item starts with what you prefer (Settings, Playback); a sound or subtitles you pick while it plays go on for as long
as the player stays open, matched by language. The place is the item's own either way, so resuming, chapters and the
scrubber are the same. What is converted is a playlist
(HLS), played with `hls.js`, which the app fetches only when it first plays one. An iPhone needs iOS 17.1 or later for
it.

Where the node is set up with [several sizes](deploying.md#films-and-sound-converted-as-they-are-watched), "Automatic"
moves between them as the link allows, and says which plays now. It begins by what the link carried when last measured,
and by what 3 Mbit/s carries when nothing is known. Picking a size stays in it, without starting the film again. "Automatic"
prefers these sizes to a file the browser plays as it is, unless the link last carried that file's rate with room to
spare. Where the playlist holds one size, the menu has heights to make the picture smaller to.

A size just moved to is made from then on, so its first piece is a few seconds coming. "Automatic" moves to a larger
size only while it holds ten seconds or more, and does not count that wait against the link.

An item opens in the first target here that fits it, inside the chrome its shape calls for: a reader for a sequence
(right to left when the item reads that way, a double page alone across a spread), a transport bar for a recorded
stream, a live badge for a live one, zoom and pan for a still, and its parts for a container. The node's own targets
that fit (replay, export) are offered beside it, and its devices under the player's button for them. When nothing fits, the app says so.

A target of the node's that draws in the app plays in a session on the node: the app shows the session's rows as a
table (its columns are the rows' fields; a live one keeps the newest row in view) or its pages in the reader, each
rendered by the node at the size it is drawn. The session ends when the player closes.

## Playing on another device

Where the node can send the item to a television or a speaker, the player's top bar has a button that lists them, each
with its model and who is using it. A press moves what plays here to that device, from the same place; a device that
takes some seconds to start says so meanwhile, and Cancel calls it off. One that will not have the item says why, and it
goes on here.

While the item is on a device, the page's play, pause, skips, scrubber, chapters and the keys (the media keys too) drive
that device, and the picture's place shows the item's artwork with what the device does, Stop there and Play here. The
item is not played here as well: opening it shows the same. Elsewhere in the app a bar at the foot says what is on the
device, and a press on it opens its page.

The node keeps the person's place for what plays on a device, so the app can be closed. Signing in takes up what the
person still has there; signing out stops it.

Where the person stopped is kept on the node: written 2 seconds after the place settles, when play pauses, when the
page is hidden, when the player closes and every 30 seconds while it moves; each write sets when it was last played,
which orders the home's row of what was begun. The reader opens at the page reached, and the browser's player at the
time reached. Reaching the end (97 % of the length, or the last page) counts the item played once and clears the
place.

## Building

The app is built with Flutter `main` at the commit `tools/sdk.lock` names in its `app` group, with
`FLUTTER_WINDOWING=true`. `clients/app/README.md` has the commands, its layout and the routes it reads.
