# cibucan-kit — API header

What a converter engine and its host share. Depends on `cibucan`, `cibucan-media` and `matroska-demuxer`; `unsafe` is
forbidden.

## A byte engine as a step

`ByteStep::new(converter)` offers a `ByteConverter` as the core's `Step`: `edges()` is one edge per ability
(`cibucan_media::edges::edges_of`, with the converter's `needs()`), and `open` turns the opened edge back into a `Spec`,
opens the session and runs it as a flow. A pump thread moves bytes between the flow's units (pooled, `UNIT_BYTES`
each, `ROOM` held) and the session. It first gives the session a signal (`Session::signal`): a session that takes it
is polled with no timeout, and the thread waits on its own condition until the session, the run (units offered,
taken, ended, cancelled) or the pool (a unit back) wakes it. A session that does not is waited on in its `poll`, at
most `WAIT_MS` at a time. A session's error ends the run; for a clock that went back, the units already made are
pulled first, and a `Chain` ends only once they reached its drains. The thread is joined when the run is dropped. The
session's output description comes from
`info()`. `converter()` gives the engine back.

Every session here takes the signal: their reader and writer threads wake it when bytes come, room is made or the
stream ends. `Fallback` hands it on to each session it runs on.

## Sessions

- `ProcessSession::spawn(Command, SessionInfo) -> Result<ProcessSession, ProviderError>`: a child as a `Session`,
  input fed by a thread from a bounded queue (a write takes 64 KiB at most), output read by another, so an output
  nobody reads stops the child;
  `holding(value)` keeps a value alive as long as the session; `id()`. `end_input` closes its standard input; `close`
  and drop kill it. `failing_as(code, status)`: a process that exits with `code` is answered with `status` (any other
  failure is internal), after its output; a write that finds it gone takes nothing.
- `each_line(from, each)`: what a process says, line by line, to its end: no byte ends it (what is no UTF-8 is U+FFFD), and
  64 KiB of a line are kept.
- `PipedSession::spawn(name, info, work)`: `work(PipeReader, PipeWriter) -> Result<(), String>` on a thread.
  `spawn_failing(..)`: the same with `Result<(), ProviderError>`, whose status the session answers with. For
  `is_clock_went_back`, a write that finds the work gone takes nothing, and the error comes after the output.
- `ReaderSession::spawn(..)`, `Quiet`: output from a reader.
- `beside(name) -> Option<PathBuf>`: a program installed beside the running one; `places_beside(name)` is where it
  looks, in order, for a host to say when it is not there.
- `output_within(Command, Duration) -> io::Result<Output>`: a program asked a question: its input empty, run to its
  end within the time, what it wrote given as `Command::output` does. One that has not ended, or whose output
  something it started still holds open, is ended with what it started (its process group on Unix, by the system's
  `kill`; its process tree on Windows, by `taskkill`, while it lives) and the error is `TimedOut`. On Unix it runs in
  a group of its own, so a signal to the host's group does not reach it meanwhile.

## Fallback

`Fallback::open(candidates: Vec<String>, format, input_again: bool, open: Box<Open>, failed: Box<Failed>)`, with
`Open = dyn FnMut(&str, Option<u64>) -> Result<Object<dyn Session>, ProviderError> + Send` and
`Failed = dyn FnMut(&str, &str) + Send`. Opens the first candidate that opens (a `busy` refusal is passed over
silently) and hands output on in whole pieces between places a decoder can begin at. A failure before any output
replays what was written (up to `REPLAY_BYTES`) to the next; after, with `input_again`, it asks for the input again
(`readiness::AGAIN`) from the first piece not handed on and drops the replacement's output before that time; else it
ends with why. A clock that went back (`error::is_clock_went_back`) is the input's: no candidate is blamed or
tried, what the conversion made is handed on, the piece it had not finished with it, and the session answers that error
once, then `ENDED`. `current()` is the candidate converting. A conversion that stopped answering has failed, and is gone on from in the
same way: one that neither takes the input offered to it nor gives output for `QUIET` (30 s; `quiet_for(Duration)`),
or gives nothing for that time after its input ended. The time runs only while it refuses input offered to it (a
write that took none, or not writable when asked) or its input has ended, and begins anew whenever it takes input or
gives output: a source that pauses is not a conversion that stopped. A thread waits on a condition for that time and
wakes the caller's signal when it passes.

## Streams followed and cut

- `mpegts::TsTracker::{new, push, cuts, carried, packet_size}`, `mpegts::sync::{find_sync, Sync, SYNC_BYTE, PACKET_SIZES}`.
  `mpegts::shown_at(packet) -> Option<u64>`: the time the frame starting in a packet is shown at, in 90 kHz ticks.
- `mp4::{Mp4Tracker, Fragment, starts_mp4}`; `fmp4::{tracks, opening_of, fragment_of, Track, Carries}`.
- `Tracker::for_format(format) -> Option<Tracker>` (TS or MP4), `push(bytes) -> Tracked { data, preamble, cuts }`,
  `Cut { at, time_ms, independent }`.
- `segment`: the two-second grid. `GRID_MS = 2000`, `EARLY_MS = 50`, `FRAME_MS = 40`; `stretch(t) = (t + 50) / 2000`;
  `due(began, here)`, `on_the_clock(t)`, `segments_of(duration_ms) -> Vec<(time, length)>`.
  `Cutter::for_format(format)`, `push(bytes) -> Vec<Segment>`, `finish() -> Option<Segment>`, `preamble()`;
  `Segment { number, time_ms, duration_ms, whole, bytes }`.
  `segments_at(begins_ms, duration_ms) -> Vec<(time, length)>`: for pictures handed on, cut at the first place at or
  after two seconds since the last; `Cutter::cutting_at(times)` cuts at exactly those (within `NEAR_MS = 10`),
  numbered by their place among them. The first segment begins at 0 with whatever comes before the first place.
- A conversion begun at any segment gives the segments one begun at 0 gives. Pictures encoded: `keep_clock` and
  `starts_at_ms: slice.begins_at_ms()`, cut on the grid; the first segment is dropped when not `whole`. Pictures
  handed on: `keep_clock` alone, `cutting_at`. Where pictures are shown in another order than they are decoded in, the
  sound of a segment's first moments lies before its place in the file: begin a segment earlier and drop that one.

## Slice

`slice::open(file: impl Read + Seek, at_ms) -> Result<Slice<R>, SliceError>`; `Slice::begins_at_ms()` (the time of its
first picture, else of its first sound: what `StreamSpec::starts_at_ms` is told) and `Read`.
`slice::between(file, at_ms, until_ms) -> Result<Slice<R>, SliceError>`: as `open`, ended before the first cluster or
fragment that begins after `until_ms` (an MP4 made into fragments: once every sample up to it is written), so some
seconds more than asked may be there and nothing up to `until_ms` in the file's order is missing.
`slice::moov_last(&mut file) -> Result<bool, SliceError>`: an MP4 whose `moov` comes after its `mdat`, which a
reader of a stream cannot place until its end, so it is read through `open` at 0.
`slice::places(file: impl Read + Seek) -> Result<Places, SliceError>`: `Places { duration_ms: Option<u64>, begins_ms:
Vec<u64> }`, each a time `open` begins at exactly when given it. Matroska: the picture track's cues (none:
`begins_ms` empty; the file is never searched). MP4: `stss` through `stts`, `ctts` and the edit list; fragmented: the
`moof`s. Sound alone: empty, since it begins anywhere.

- Matroska (`slice::matroska`): the EBML header, the Segment with an unknown size, Info and Tracks, then everything
  from the cluster at or before `at_ms` (by the cues, preferring the picture track's; without cues by a search on the
  clusters' times, preferring one that begins with a keyframe) to the end. Timestamps are the file's own. A cue that
  names a picture inside a cluster is begun at that picture: the cluster is written again from it, the other tracks
  from its time on.
- MP4 (`slice::mp4`, and `open` when the file begins with an MP4's box): a fragmented MP4 from the last sync
  picture shown at or before `at_ms` (sound alone: its last sample). `ftyp`, then a `moov` with each track as it is
  (`stsd` entries, `tkhd`, `mdhd`, the other boxes of `minf`), its tables empty, no `edts`, and `mvex`; then `moof`
  and `mdat` made as they are read, a fragment every two seconds of the tracks' time and at most 16 MiB, each
  track's samples in one run per description. Times are on the item's clock: edit lists are counted in (an empty
  edit makes a track later, a media time earlier), offsets of `ctts` v0 or v1 are written signed (`trun` v1). The
  other tracks begin at their sample shown at or before the picture; where the first picture is after the time, at
  the time. Pictures, sound and text are carried (`vide`, `soun`, `sbtl`, `subt`, `text`,
  `clcp`), other tracks (`tmcd`, `hint`, `meta`) left out; a text sample shown when the slice begins is written at
  its beginning, lasting what is left of it. An MP4 already in fragments is copied as it is, every track with it. Tables read: `stts`, `ctts`, `stss` (absent: all sync), `stsc`, `stsz`/`stz2`,
  `stco`/`co64`; samples are walked through them as they go, nothing held twice. Bounds: a `moov` of at most 256
  MiB, a million boxes at the top, a sample of at most 64 MiB, counts no larger than their boxes, a track of at most
  as many samples as a `moov` at its bound sizes one by one (64 Mi), a fragment of at most 65,536 samples, every byte
  named inside the file, sums of the file's numbers checked, else `NotMp4` in words. An MP4 already in fragments (`mvex`) is copied from the `moof` whose
  picture run begins with a sync sample at or before the time, found by walking the top boxes.
- `SliceError::{Io, NotMatroska, NotMp4, NoCluster}`.
