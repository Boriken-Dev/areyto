import 'dart:typed_data';

import 'package:caney_access/caney_access.dart' show SignInRequest;

import 'models.dart';

/// Why the node refused a request: its `Refusal` (`error`, `code`), or why it could not be reached.
class ApiRefusal implements Exception {
  const ApiRefusal(this.status, this.message, {this.code, this.retryAfter, this.why = const []});

  final int status;
  final String message;
  final String? code;

  /// How long a node too busy to answer asks to be left before it is asked again.
  final Duration? retryAfter;

  /// What the node's providers say of why nothing fits what was asked, each a sentence for a person.
  final List<String> why;

  bool get unauthorized => status == 401;

  @override
  String toString() => message;
}

/// What the app asks of its node. The app talks to its own node only; items of other nodes reach it through that one.
abstract interface class AreytoApi {
  /// Any route of the node: its answer as a plain tree, the body sent the same way; outside 2xx throws [ApiRefusal].
  /// For what only one deferred part asks, whose paths and models load with it.
  Future<Object?> send(String method, String path, {Map<String, String>? query, Object? body, Future<void>? cancel});

  /// A page of the items [query] (the text form) matches, with the result's facet counts and the views it fills, as
  /// a list shows them (no chapters, no tracks: [item] has those). [sort] is the node's order: `played` puts what the
  /// person played latest first, empty is by id. When [cancel] completes first the request is dropped where the
  /// client can, and the call throws. The facet values to filter by come only with [counts].
  Future<ItemsPage> items({
    String query = '',
    int offset = 0,
    int limit = 100,
    String sort = '',
    bool counts = false,
    Future<void>? cancel,
  });

  /// One item with its facet values and parts.
  Future<ItemDetail> item(String ref);

  /// The content types the node knows: card shapes, list columns, facet titles.
  Future<Catalog> catalog();

  /// The map's clusters and lines for [query] at [zoom], inside [box] (`west,south,east,north`) when given.
  Future<MapAnswer> map({String query = '', required int zoom, String? box});

  /// The tile sets the node serves.
  Future<List<TileSet>> tileSets();

  /// A tile set's address template, `{z}/{x}/{y}` left for the map to fill; [headers] open it.
  String tileTemplate(String set);

  /// The headers every request carries: the person's key or sign-in as the bearer; none where the browser's cookie
  /// signs the page in, which the browser sends itself.
  Map<String, String> get headers;

  /// The timeline's histogram for [query], counted per [unit] (`year`, `month`, `day`).
  Future<Timeline> timeline({String query = '', String unit = 'year'});

  /// The entities and relations of [query]'s items.
  Future<Graph> graph({String query = ''});

  /// The node's targets that can take an item.
  Future<List<Offer>> targets(String ref);

  /// What the node gives of an item besides its playback choices, what goes along with it among them (`GET
  /// /api/v1/items/{ref}/outputs`). Dropped when [cancel] completes first, where the client can; the call then throws.
  Future<List<OutputOffer>> outputs(String ref, {Future<void>? cancel});

  /// The bytes at [path], an address of the node's that one of its answers named, of the media type [accept]. Dropped
  /// as [outputs] is.
  Future<Uint8List> read(String path, {required String accept, Future<void>? cancel});

  /// Where an item is given in whichever of its formats the [read] of it takes, no larger than [maxEdge] pixels on its
  /// longer side when that is given: the file itself when it fits, else what the node makes of it.
  String contentUrl(String ref, {int? maxEdge});

  /// An item's parts (a container's members, a whole's slices) that [query] (the text form) answers too, each an item
  /// of its own: those in view unless it says otherwise (`visibility:any`).
  Future<List<Item>> parts(String ref, {String query = ''});

  /// Sets whether [ref] is in view for everyone: [visibility] is `shown` or `hidden` (`PUT
  /// /api/v1/items/{ref}/visibility`); answers the item as it is now. Refused with 403 without the right to change
  /// metadata. A person's own hiding is [setHidden].
  Future<Item> setVisibility(String ref, String visibility);

  /// Makes the asking person an entry of [ref] spanning its chapters [first] to [last] (from 0, both included), called
  /// [title]; answers the new item. Refused with 403 without the right.
  Future<Item> makePart(String ref, {required String title, required int first, required int last});

  /// The address of [ref]'s picture in [role] (`poster`, `backdrop`, ...), no larger than [edge] pixels on its longer
  /// side; [headers] open it. Ask only for a role the item's `art` names.
  String artworkUrl(String ref, String role, {int edge = 512});

  /// The address of the picture of [ref]'s chapter at [place] ([Chapter.art]); [headers] open it. The node makes it when
  /// it is first asked for.
  String chapterArtUrl(String ref, int place, {int edge = 512});

  /// What the node's lookups found [ref] may be, by provider, and whether the asking person may choose.
  Future<ItemMatches> matches(String ref);

  /// The asking person's choice for [ref] among [provider]'s candidates: the one keyed [key], none of them ([none]),
  /// or a search again ([again]). Refused with 403 without the right to change metadata.
  Future<void> chooseMatch(String ref, {required String provider, String? key, bool none = false, bool again = false});

  /// The address of the picture of [provider]'s candidate at [index] for [ref], no larger than [edge] pixels.
  String candidatePictureUrl(String ref, String provider, int index, {int edge = 256});

  /// A ticket and URL to read an item's bytes.
  Future<Ticket> ticket(String ref);

  /// How the node can give [ref] to a client that asks [ask] (`POST /api/v1/items/{ref}/playback`): its choices, best
  /// first, each with a ticketed address.
  Future<Playback> playback(String ref, PlaybackAsk ask);

  /// Starts a session of one of the node's targets for an item at a destination, from [start], and with [paused]
  /// loaded to stand there until told to play, which only a target that plays on a device takes. Answers the session's
  /// id.
  Future<String> play(
    String ref, {
    required String target,
    String destination = '',
    Duration? start,
    bool paused = false,
  });

  /// The asking person's sessions, and everyone's with the right to manage them. The node forgets one that ended or
  /// failed once it has answered it.
  Future<List<TargetSession>> sessions();

  /// Tells a session to do [name], with [value] where the command takes one; refused with 409 and why when it cannot.
  Future<void> command(String session, String name, [Object? value]);

  /// The libraries: the sections the app shows. Refused with 401 when the key the app holds is not accepted.
  Future<List<LibraryInfo>> libraries({Future<void>? cancel});

  /// The asking person's own state of an item (`GET /api/v1/items/{ref}/state`); an empty one when they have none.
  Future<UserState> state(String ref);

  /// Writes where the asking person is in an item, or with [finished] that they played it to its end, changing
  /// nothing else of their state (`PUT /api/v1/items/{ref}/state/place`); answers their state as kept.
  Future<UserState> putPlace(String ref, {int? positionMs, int? unit, bool finished = false});

  /// Takes [ref] out of the asking person's own view, or brings it back, changing nothing else of their state (`PUT
  /// /api/v1/items/{ref}/state/hidden`); answers their state as kept.
  Future<UserState> setHidden(String ref, bool hidden);

  /// A `records` session's rows from [offset], at most [count] (the node keeps it to 100), each a map of column to
  /// value; fewer, or none, at the end so far. A live item's grow.
  Future<List<Map<String, Object?>>> rows(String session, {int offset = 0, int count = 100});

  /// A `pages` session's [unit] rendered at [width] by [height] pixels.
  Future<PagePixels> page(String session, int unit, {required int width, required int height});

  /// Stops one of the node's sessions.
  Future<void> stop(String session);

  /// Who the node takes this client for (`GET /api/v1/account`); refused with 401 when nobody: no token, or one it no
  /// longer takes.
  Future<AccountInfo> account();

  /// Gives the asking account a new key in place of its own (`POST /api/v1/account/key`), answered once; a client that
  /// signs in with the old one goes on with the new one.
  Future<String> newKey();

  /// Sends one request of a sign-in, with no bearer, and answers the status and what the node said as plain data, a
  /// refusal too whatever its status. A node that cannot be reached throws an [ApiRefusal]. A response without wire
  /// data has a null answer. [cookie] asks the node to set the browser's cookie. [givenUp] aborts the request.
  Future<(int status, Object? answer)> signIn(
    SignInRequest request, {
    required Future<void> givenUp,
    bool cookie = false,
  });

  /// Ends the sign-in this client holds, for every process of the node, and takes back the browser's cookie. A key is
  /// no sign-in: the node refuses it with 400. With [everywhere], every sign-in of the account ends, wherever it was
  /// made (`POST /api/v1/sign-out?everywhere=true`); a key may ask that, and stays. The request is ended when [cancel]
  /// completes: its late answer then changes no cookie.
  Future<void> signOut({bool everywhere = false, Future<void>? cancel});

  /// Every sign-in of the asking account, the one this client holds marked `current` (`GET
  /// /api/v1/account/sessions`).
  Future<List<AccountSignIn>> signIns();

  /// Ends one sign-in of the asking account by its [id] (`DELETE /api/v1/account/sessions/{id}`); refused with 404 when
  /// it is not one of the account's. Ending the one this client holds signs it out.
  Future<void> endSignIn(String id);

  /// Ends every sign-in of the account but the one this client holds (`POST /api/v1/sign-out?others=true`).
  Future<void> signOutOthers();
}
