//! Well-known spellings of the words that cross the contract.
//!
//! Every such word is a lowercase string, never an enum: an extension that uses a word this build has not heard of
//! still loads and is still read. The constants here are the spellings everyone agrees on; a list named `ALL` is the
//! set the core treats specially, and any other word is kept and shown as it is.

/// Where a metadata provider reads and writes ([`MetadataInfo::location`](crate::kinds::metadata::MetadataInfo)).
pub mod location {
    /// Inside the item's own bytes: EXIF, ID3, an EPUB's package document.
    pub const EMBEDDED: &str = "embedded";
    /// A file beside the item: `movie.nfo`, `ComicInfo.xml`, an XMP sidecar.
    pub const SIDECAR: &str = "sidecar";
    /// The source's extended attributes of the item.
    pub const XATTR: &str = "xattr";
    /// A service reached over the network.
    pub const ONLINE: &str = "online";
    /// The record a remote catalog already paired with the item.
    pub const REMOTE: &str = "remote";
}

/// How an item kind's card is drawn ([`ItemKindInfo::card`](crate::kinds::content_type::ItemKindInfo)).
pub mod card {
    /// Tall, 2:3: a film poster, a book cover.
    pub const POSTER: &str = "poster";
    /// Wide, 16:9: an episode still, a capture's activity strip.
    pub const WIDE: &str = "wide";
    /// Square: a photo, an album.
    pub const SQUARE: &str = "square";
    /// Taller than square, 3:4: a comic's cover.
    pub const PORTRAIT: &str = "portrait";
}

/// The axis of a [`Position`](crate::shape::Position) in a set.
pub mod axis {
    /// A season of a series.
    pub const SEASON: &str = "season";
    /// An episode of a season.
    pub const EPISODE: &str = "episode";
    /// A volume of a series.
    pub const VOLUME: &str = "volume";
    /// An issue of a volume.
    pub const ISSUE: &str = "issue";
    /// A chapter of a volume.
    pub const CHAPTER: &str = "chapter";
    /// A part of a whole: a film in a franchise, a file of a capture session.
    pub const PART: &str = "part";
    /// A disc of an album.
    pub const DISC: &str = "disc";
    /// A track of a disc.
    pub const TRACK: &str = "track";
    /// A story arc.
    pub const ARC: &str = "arc";
    /// A channel of a lineup.
    pub const CHANNEL: &str = "channel";
    /// A page.
    pub const PAGE: &str = "page";
}

/// What an [`Entity`](crate::facets::Entity) is.
pub mod entity {
    /// A person.
    pub const PERSON: &str = "person";
    /// A network host.
    pub const HOST: &str = "host";
    /// An organisation.
    pub const ORGANISATION: &str = "organisation";
    /// A fictional character.
    pub const CHARACTER: &str = "character";
    /// A device: a camera, a sensor.
    pub const DEVICE: &str = "device";
    /// A named place.
    pub const PLACE: &str = "place";
    /// A tag a person made.
    pub const TAG: &str = "tag";
}

/// What a [`Relation`](crate::facets::Relation) says.
pub mod relation {
    /// Two hosts exchanged traffic.
    pub const TALKED_TO: &str = "talked_to";
    /// Two entities appear in one item.
    pub const APPEARS_WITH: &str = "appears_with";
    /// A person made a work.
    pub const AUTHOR_OF: &str = "author_of";
    /// An entity or item belongs to another.
    pub const PART_OF: &str = "part_of";
}

/// The kind of a [`Selector`](crate::facets::Selector): which slice of an item a part is. The core reads `time`,
/// `units` and `region` ([`crate::selector`]); the others are the content type's.
pub mod selector {
    /// A time range from the item's start, `START_MS-END_MS`; `START_MS-` runs to the end.
    pub const TIME: &str = "time";
    /// A range of a sequence's units, `FIRST-LAST`, from zero, both included: pages, an EPUB's spine documents.
    pub const UNITS: &str = "units";
    /// A rectangle of a picture, `X,Y,W,H` as fractions of its width and height.
    pub const REGION: &str = "region";
    /// One flow of a capture, by its key.
    pub const FLOW: &str = "flow";
    /// A filter expression in the content type's own syntax (a capture filter).
    pub const FILTER: &str = "filter";
}

/// What a [`FacetDef`](crate::facets::FacetDef)'s values are.
pub mod value {
    /// A term of a vocabulary.
    pub const TERM: &str = "term";
    /// Free text.
    pub const TEXT: &str = "text";
    /// A number, in the facet's unit.
    pub const NUMBER: &str = "number";
    /// True or false.
    pub const BOOL: &str = "bool";
    /// A date or a time.
    pub const DATE: &str = "date";
    /// An entity's id.
    pub const ENTITY: &str = "entity";
    /// A place.
    pub const PLACE: &str = "place";
}

/// What a facet may be used for in the views ([`FacetDef::use_for`](crate::facets::FacetDef)).
pub mod use_for {
    /// Narrowing a list.
    pub const FILTER: &str = "filter";
    /// Grouping a list.
    pub const GROUP: &str = "group";
    /// Ordering a list.
    pub const SORT: &str = "sort";
    /// Placing on the map.
    pub const MAP: &str = "map";
    /// Drawing in the graph.
    pub const GRAPH: &str = "graph";
}

/// Who wrote a value, as the prefix of a [`FacetValue::source`](crate::facets::FacetValue).
pub mod source {
    /// An enricher: `enricher:<id>`.
    pub const ENRICHER: &str = "enricher";
    /// A metadata provider: `metadata:<id>`.
    pub const METADATA: &str = "metadata";
    /// A content type: `type:<id>`.
    pub const TYPE: &str = "type";
    /// A person: `person:<id>`. A person's values are the top layer.
    pub const PERSON: &str = "person";
    /// What a source says of everything it holds: `source:<id>`.
    pub const SOURCE: &str = "source";

    /// `<prefix>:<id>`.
    pub fn of(prefix: &str, id: &str) -> String {
        format!("{prefix}:{id}")
    }
}

/// What an enricher reads ([`EnricherInfo::input`](crate::kinds::enricher::EnricherInfo)).
pub mod input {
    /// The item's record and facets only.
    pub const RECORD: &str = "record";
    /// The item's bytes.
    pub const BYTES: &str = "bytes";
    /// Decoded frames of a video or images of a sequence.
    pub const FRAMES: &str = "frames";
    /// Rendered pages.
    pub const PAGES: &str = "pages";
    /// The item's text.
    pub const TEXT: &str = "text";
}

/// When an enricher runs ([`EnricherInfo::when`](crate::kinds::enricher::EnricherInfo)).
pub mod when {
    /// As each new item is indexed.
    pub const INGEST: &str = "ingest";
    /// When the node is idle.
    pub const IDLE: &str = "idle";
    /// Only when a person asks.
    pub const ON_DEMAND: &str = "on_demand";
}

/// Where work may run ([`EnricherInfo::compute`](crate::kinds::enricher::EnricherInfo), a job's device). A device is
/// one of these, optionally with an index: `npu:0`.
pub mod compute {
    /// The processor.
    pub const CPU: &str = "cpu";
    /// A graphics processor.
    pub const GPU: &str = "gpu";
    /// A neural processor.
    pub const NPU: &str = "npu";
    /// A service off this node.
    pub const REMOTE: &str = "remote";
}

/// What a source can do beyond listing and opening ([`SourceInfo::capabilities`](crate::kinds::source::SourceInfo)).
/// A slot is offered only when its capability is listed: an offer is permission to call.
pub mod capability {
    /// `xattr` and `set_xattr`.
    pub const XATTR: &str = "xattr";
    /// `write`, for small files.
    pub const WRITE: &str = "write";
    /// `create`, for large objects.
    pub const CREATE: &str = "create";
    /// `remove`.
    pub const REMOVE: &str = "remove";
    /// `changes`.
    pub const CHANGES: &str = "changes";
    /// `locate`.
    pub const LOCATE: &str = "locate";
    /// `ByteStream::seek` on what `open` answers.
    pub const SEEK: &str = "seek";
    /// `metadata`.
    pub const METADATA: &str = "metadata";
}

/// What happened to an entry, in a [`Change`](crate::kinds::source::Change).
pub mod change {
    /// A new entry.
    pub const ADDED: &str = "added";
    /// An entry whose bytes or stamp changed.
    pub const CHANGED: &str = "changed";
    /// An entry that is gone.
    pub const REMOVED: &str = "removed";
}

/// How a converter's output can be sought ([`Edge::seek`](crate::kinds::converter::Edge)).
pub mod seek {
    /// Not at all: read from the start.
    pub const NONE: &str = "none";
    /// By seeking the input.
    pub const BY_INPUT: &str = "by_input";
    /// By time.
    pub const BY_TIME: &str = "by_time";
}

/// A play target's mode ([`TargetInfo::mode`](crate::kinds::play_target::TargetInfo)).
pub mod mode {
    /// Drawn in the app.
    pub const RENDER: &str = "render";
    /// Sent to a receiver on the network.
    pub const CAST: &str = "cast";
    /// Replayed onto a network interface.
    pub const REPLAY: &str = "replay";
    /// Streamed to a tool, a person or an endpoint.
    pub const STREAM: &str = "stream";
    /// Written to a source or downloaded.
    pub const EXPORT: &str = "export";
    /// Every mode the core offers a picker for.
    pub const ALL: [&str; 5] = [RENDER, CAST, REPLAY, STREAM, EXPORT];
}

/// Where a play target runs ([`TargetInfo::runs_in`](crate::kinds::play_target::TargetInfo)).
pub mod runs_in {
    /// In the app.
    pub const APP: &str = "app";
    /// In the server.
    pub const SERVER: &str = "server";
    /// In a helper process the server starts.
    pub const HELPER: &str = "helper";
}

/// What a render target draws into ([`TargetInfo::output`](crate::kinds::play_target::TargetInfo)).
pub mod output {
    /// A texture the app composites.
    pub const TEXTURE: &str = "texture";
    /// A still image.
    pub const IMAGE: &str = "image";
    /// Pages, one at a time or in spreads.
    pub const PAGES: &str = "pages";
    /// Sound only.
    pub const AUDIO: &str = "audio";
    /// The platform's own player.
    pub const PLATFORM: &str = "platform";
    /// Rows that follow the item's clock: packets, lines, samples.
    pub const RECORDS: &str = "records";
    /// A 3D scene.
    pub const SCENE: &str = "scene";
}

/// What a play target's destination is ([`Destination::kind`](crate::kinds::play_target::Destination)).
pub mod destination {
    /// The app's own window.
    pub const WINDOW: &str = "window";
    /// A receiver on the network.
    pub const RECEIVER: &str = "receiver";
    /// A network interface.
    pub const INTERFACE: &str = "interface";
    /// A tool on this node.
    pub const TOOL: &str = "tool";
    /// Another person.
    pub const PERSON: &str = "person";
    /// An address: SRT, RTMP, UDP.
    pub const ENDPOINT: &str = "endpoint";
    /// A source that can create objects.
    pub const SOURCE: &str = "source";
}

/// The access right a play target requires ([`TargetInfo::right`](crate::kinds::play_target::TargetInfo)).
pub mod right {
    /// Playing in the app.
    pub const PLAY: &str = "play";
    /// Casting.
    pub const CAST: &str = "play.cast";
    /// Replaying onto a network.
    pub const REPLAY: &str = "play.replay";
    /// Streaming to a tool or an endpoint.
    pub const STREAM: &str = "play.stream";
    /// Sharing with another person.
    pub const SHARE: &str = "play.share";
    /// Exporting.
    pub const EXPORT: &str = "export";
}

/// The state of a play session ([`SessionState::state`](crate::kinds::play_target::SessionState)).
pub mod state {
    /// Starting: connecting, buffering, converting.
    pub const STARTING: &str = "starting";
    /// Playing or transferring.
    pub const PLAYING: &str = "playing";
    /// Paused.
    pub const PAUSED: &str = "paused";
    /// Finished.
    pub const ENDED: &str = "ended";
    /// Stopped by a failure.
    pub const FAILED: &str = "failed";
}

/// A play session's commands ([`Command::name`](crate::kinds::play_target::Command)), by the structure they belong
/// to. A target answers `unsupported` for a command its mode has not got.
pub mod command {
    /// Transport: start or resume.
    pub const PLAY: &str = "play";
    /// Transport: pause.
    pub const PAUSE: &str = "pause";
    /// Transport: go to a time; the value is milliseconds.
    pub const SEEK: &str = "seek";
    /// Transport: the playback rate.
    pub const RATE: &str = "rate";
    /// Transport: choose a track; the value is its index.
    pub const TRACK: &str = "track";
    /// Device volume in thousandths.
    pub const VOLUME: &str = "volume";
    /// Device mute, as a bool.
    pub const MUTE: &str = "mute";
    /// Stop a remote item.
    pub const STOP: &str = "stop";
    /// Transport: jump to the live edge.
    pub const GO_LIVE: &str = "go_live";
    /// Reader: go to a unit; the value is its index.
    pub const GOTO: &str = "goto";
    /// Reader: the next unit.
    pub const NEXT: &str = "next";
    /// Reader: the previous unit.
    pub const PREVIOUS: &str = "previous";
    /// Reader: spreads on or off.
    pub const SPREADS: &str = "spreads";
    /// Reader: the reading direction.
    pub const DIRECTION: &str = "direction";
    /// Still: zoom.
    pub const ZOOM: &str = "zoom";
    /// Still: pan.
    pub const PAN: &str = "pan";
    /// Rows: follow the clock.
    pub const FOLLOW: &str = "follow";
    /// Rows: a filter.
    pub const FILTER: &str = "filter";
    /// Transfer: stop.
    pub const CANCEL: &str = "cancel";
}

/// A notice's level ([`Notice::level`](crate::models::Notice)).
pub mod level {
    /// Worth knowing.
    pub const INFO: &str = "info";
    /// Something was not as expected, and was handled.
    pub const WARNING: &str = "warning";
    /// Something failed.
    pub const ERROR: &str = "error";
}

/// A sensitivity level ([`Sensitivity::level`](crate::facets::Sensitivity)), from least to most.
pub mod sensitivity {
    /// Anyone may see it.
    pub const PUBLIC: &str = "public";
    /// Anyone on this node's accounts.
    pub const INTERNAL: &str = "internal";
    /// Personal data.
    pub const PERSONAL: &str = "personal";
    /// Credentials, keys and the like.
    pub const SECRET: &str = "secret";
    /// Every level, least first.
    pub const ALL: [&str; 4] = [PUBLIC, INTERNAL, PERSONAL, SECRET];
}

/// The anchor of a value inside its item ([`Anchor::kind`](crate::facets::Anchor)).
pub mod anchor {
    /// A box on a unit: `unit`, `x`, `y`, `w`, `h`, normalised to 0..1.
    pub const BOX: &str = "box";
    /// A time range: `start_ms`, `end_ms`.
    pub const TIME: &str = "time";
    /// A range of packets: `first`, `last`.
    pub const PACKETS: &str = "packets";
    /// A flow: `key`.
    pub const FLOW: &str = "flow";
    /// A range of text on a unit: `unit`, `start`, `end`.
    pub const TEXT: &str = "text";
}

/// What a [`Geometry`](crate::place::Geometry) is.
pub mod geometry {
    /// One point.
    pub const POINT: &str = "point";
    /// An area: a box or a polygon.
    pub const REGION: &str = "region";
    /// A track of timed points.
    pub const TRACK: &str = "track";
}

/// Why an item has a place ([`PlaceValue::reason`](crate::place::PlaceValue)).
pub mod place_reason {
    /// Where a photo was taken.
    pub const TAKEN_AT: &str = "taken_at";
    /// Where traffic came from.
    pub const SOURCE: &str = "source";
    /// Where traffic went.
    pub const DESTINATION: &str = "destination";
    /// Where a host is.
    pub const HOST: &str = "host";
    /// What a camera points at.
    pub const SUBJECT: &str = "subject";
    /// Where something was recorded.
    pub const RECORDED_AT: &str = "recorded_at";
    /// Where something was published.
    pub const PUBLISHED_IN: &str = "published_in";
}

/// Why an item has a time ([`TimeValue::reason`](crate::time::TimeValue)).
pub mod time_reason {
    /// When a photo was taken.
    pub const TAKEN: &str = "taken";
    /// When packets were captured.
    pub const CAPTURED: &str = "captured";
    /// When something was recorded.
    pub const RECORDED: &str = "recorded";
    /// When it was broadcast.
    pub const AIRED: &str = "aired";
    /// When it was released.
    pub const RELEASED: &str = "released";
    /// When it was published.
    pub const PUBLISHED: &str = "published";
    /// When it was created.
    pub const CREATED: &str = "created";
    /// When it was last changed.
    pub const MODIFIED: &str = "modified";
}

/// How exact a time is ([`TimeValue::precision`](crate::time::TimeValue)).
pub mod precision {
    /// To the second.
    pub const SECOND: &str = "second";
    /// To the day.
    pub const DAY: &str = "day";
    /// To the month.
    pub const MONTH: &str = "month";
    /// To the year.
    pub const YEAR: &str = "year";
    /// About then.
    pub const APPROXIMATE: &str = "approximate";
}

/// The kind of an [`ArtRef`](crate::models::ArtRef).
pub mod art {
    /// A poster.
    pub const POSTER: &str = "poster";
    /// A cover.
    pub const COVER: &str = "cover";
    /// A background.
    pub const BACKDROP: &str = "backdrop";
    /// A thumbnail.
    pub const THUMB: &str = "thumb";
    /// A logo.
    pub const LOGO: &str = "logo";
    /// A frame of an episode or a film: a still.
    pub const STILL: &str = "still";
}

/// Whether an entry of the catalog is in view: listed, counted and searched. Only [`SHOWN`](visibility::SHOWN) is in
/// view; every other word, one this build has not heard of included, keeps the entry and everything under it out of
/// view. Being out of view is tidiness, not access: an entry opened by its id answers as the rights allow.
pub mod visibility {
    /// In view: every entry unless someone says otherwise.
    pub const SHOWN: &str = "shown";
    /// Out of view until someone shows it again.
    pub const HIDDEN: &str = "hidden";
    /// Out of view until someone keeps it (sets it shown) or its end passes: then an entry with no file of its own is
    /// forgotten, and one with a file stays, hidden.
    pub const TEMPORARY: &str = "temporary";
    /// The words this build knows.
    pub const ALL: [&str; 3] = [SHOWN, HIDDEN, TEMPORARY];
}
