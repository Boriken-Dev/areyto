# The app

`clients/app` is the Flutter client of one node. It signs in, shows the catalog by section and plays what a target can
take. It reads only its node's API, in Guatiao's wire encoding, and knows no type of content: every word for an item,
a facet or a target comes from the node.

It is drawn for a phone first, and dark, so the items' pictures carry the screen. The frame follows the window's
width: below 600 logical pixels a bottom bar under a see-through top bar, to 840 a rail, beyond that an extended rail.
Search is one tap away from every section and every item's page. Touch targets are at least 48 pixels, and while a
page loads it shows placeholders shaped like its cards.

## Signing in

The app asks for the node's address, then an account's name and password, which the node exchanges for a token
(`POST /api/v1/sign-in`). The token is kept in memory only and sent with every request; when it runs out (`[access]
sign_in_s`, 12 hours by default) or the node stops taking it, the app asks for the password again. Signing out ends
the sign-in on the node. A key made with `areyto key` (it starts `ck_`) can be typed in the password field instead,
with any name; it signs in until it is removed.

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
  bytes, over the node's own tiles.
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
its kind shows first, the overview, then Play (Resume when begun). Its chapters are a strip of cards to jump to, its
parts (tracks, episodes, issues) a list, and every facet value is listed with where it came from. "Make an entry" picks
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
pause, back 10 and forward 30 seconds, a scrubber with each chapter's start marked on it, and the list of chapters;
a tap in the middle hides and shows them, and they hide by themselves only over a moving picture. A picture opens in
the still view with the next and previous of the set it was opened from; one that fails to load says so, with a retry.

An item opens in the first target here that fits it, inside the chrome its shape calls for: a reader for a sequence
(right to left when the item reads that way, a double page alone across a spread), a transport bar for a recorded
stream, a live badge for a live one, zoom and pan for a still, and its parts for a container. The node's own targets
that fit (replay, export, casting) are offered beside it. When nothing fits, the app says so.

A target of the node's that draws in the app plays in a session on the node: the app shows the session's rows as a
table (its columns are the rows' fields; a live one keeps the newest row in view) or its pages in the reader, each
rendered by the node at the size it is drawn. The session ends when the player closes.

Where the person stopped is kept on the node: written 2 seconds after the place settles, when play pauses, when the
page is hidden, when the player closes and every 30 seconds while it moves; each write sets when it was last played,
which orders the home's row of what was begun. The reader opens at the page reached, and the browser's player at the
time reached. Reaching the end (97 % of the length, or the last page) counts the item played once and clears the
place.

## Building

The app is built with Flutter `main` at the commit `tools/sdk.lock` names in its `app` group, with
`FLUTTER_WINDOWING=true`. `clients/app/README.md` has the commands, its layout and the routes it reads.
