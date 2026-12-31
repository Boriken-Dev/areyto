//! Sign-ins as sessions in the catalog: coqui-access-kit's [`Sessions`] over the people's records, so each can be
//! listed, renewed by use and ended on its own, by any process on the catalog.
//!
//! A token is `<id>.<secret>`; the catalog keeps the id and a digest of the secret, never the token. Checking one reads
//! its record and writes nothing: what a request leaves to write (that the session was used, from where) goes to a
//! thread of the node's own ([`SignIns`]), at most every few minutes a session. Beside each session areyto keeps a
//! [`Note`]: the address it was made from and last used from, and when the certificate it was made with ends.
//!
//! An account of the directory is asked again by its id ([`SignIns::who`]) at most every [`RECHECK`], off the request
//! once this process has an answer: one disabled or gone there ends every session of it. A directory that does not
//! answer is no refusal until [`SILENT_MOST`] has passed since its last answer; then requests are `unavailable`.

extern crate alloc;

use alloc::borrow::Cow;
use alloc::collections::{BTreeMap, BTreeSet};
use alloc::sync::Arc;
use core::time::Duration;
use std::sync::mpsc::{Receiver, Sender, SyncSender, channel, sync_channel};
use std::sync::{Mutex, PoisonError, RwLock};

use areyto_api::guatiao::{FromValue, Schema, ToValue};
use coqui_access::{Factor, methods};
use coqui_access_kit::db::DbTable;
use coqui_access_kit::session::{
    Checked, Issued, Marks, Session, SessionLimits, SessionRecord, Sessions, SignedIn,
    StandingSession, Which,
};
use coqui_access_kit::table::{Keyed, Table as _};

use crate::access::{Access, AccessError, Who};
use crate::error::ApiError;

/// A clock in seconds since the Unix epoch: the system's, or a test's own.
pub type Clock = Arc<dyn Fn() -> i64 + Send + Sync>;

/// The system's clock.
pub fn system_clock() -> Clock {
    Arc::new(now)
}

/// Seconds since the Unix epoch, by the system's clock.
pub(crate) fn now() -> i64 {
    areyto_core::nodes::now_ms() / 1000
}

/// How long a sign-in lasts when `[access]` says neither `sign_in_s` nor `sign_in_idle_s`: twelve hours.
pub const SIGN_IN_LASTS: Duration = Duration::from_secs(12 * 60 * 60);
/// How often an account of the directory is asked again, at most: fifteen minutes.
pub const RECHECK: Duration = Duration::from_secs(15 * 60);
/// How long a sign-in of the directory's stands while the directory does not answer: a day since its last answer.
pub const SILENT_MOST: Duration = Duration::from_secs(24 * 60 * 60);
/// How often a session's last use and its address are written, at most: five minutes.
pub const USE_NOTED: Duration = Duration::from_secs(5 * 60);
/// A directory that never answered this process is asked again after a minute, not [`RECHECK`].
const UNANSWERED_RETRY: i64 = 60;

/// The longest a session's device text may be.
const DEVICE_MOST: usize = 64;

/// How long sign-ins last: the most from when one is made, and the most unused.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Lasting {
    /// `[access] sign_in_s`: the longest a sign-in lasts from when it is made.
    pub most: Option<Duration>,
    /// `[access] sign_in_idle_s`: it ends when not used for so long.
    pub idle: Option<Duration>,
}

impl Lasting {
    /// The sessions' limits: neither said is [`SIGN_IN_LASTS`] from when a sign-in is made.
    fn limits(self) -> SessionLimits {
        let secs = |d: Duration| d.as_secs().max(1);
        let (most, idle) = match (self.most, self.idle) {
            (None, None) => (Some(SIGN_IN_LASTS.as_secs()), None),
            (most, idle) => (most.map(secs), idle.map(secs)),
        };
        SessionLimits::DEFAULT.lasts_s(most).idle_s(idle)
    }
}

/// What areyto keeps of a sign-in beside its session, under the session's id.
#[derive(Debug, Clone, PartialEq, Eq, ToValue, FromValue, Schema)]
#[map(crate = ::areyto_api::guatiao)]
pub struct Note {
    /// The session's id.
    pub session: String,
    /// Whose it is: the account's id.
    pub person: String,
    /// The address it was made from, when known.
    pub made_from: Option<String>,
    /// The address it was last used from, when known.
    pub used_from: Option<String>,
    /// When that use was noted, in seconds since the Unix epoch.
    pub used_unix: Option<i64>,
    /// When the certificate it was made with ends, in seconds since the Unix epoch; none for a password's.
    pub certificate_until: Option<i64>,
}

impl Keyed for Note {
    fn key(&self) -> Cow<'_, str> {
        Cow::Borrowed(&self.session)
    }

    fn account(&self) -> Option<Cow<'_, str>> {
        Some(Cow::Borrowed(&self.person))
    }
}

/// What a sign-in was made with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Proof {
    /// The account's password.
    Password,
    /// The client certificate with this fingerprint, pinned to the account.
    Certificate(String),
    /// The client certificate with this fingerprint, matched to the account by what it says.
    Named(String),
}

impl Proof {
    /// The method's word in the sign-in rules.
    pub fn method(&self) -> &'static str {
        match self {
            Proof::Password => methods::PASSWORD,
            Proof::Certificate(_) | Proof::Named(_) => methods::CERTIFICATE,
        }
    }
}

/// A sign-in that stands, as a request's token says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignIn {
    /// The account's id.
    pub person: String,
    /// What it was made with.
    pub proof: Proof,
    /// Its session's id.
    pub session: String,
    /// How long it has left from now if it is not used again.
    pub left: Duration,
    /// The latest it can last, used or not (seconds since the Unix epoch): its fixed end, its certificate's; `None`
    /// while use keeps moving its end.
    pub until: Option<i64>,
}

/// What a new sign-in is made of.
#[derive(Debug, Clone)]
pub struct Made<'a> {
    /// Who signed in.
    pub who: &'a Who,
    /// With what.
    pub proof: &'a Proof,
    /// When the certificate it was made with ends, in seconds since the Unix epoch.
    pub certificate_until: Option<i64>,
    /// For a browser's page (its cookie) rather than a program: each kind counts apart toward the most one person holds.
    pub page: bool,
    /// The request's `User-Agent`, untrusted.
    pub agent: Option<&'a str>,
    /// The address it came from.
    pub from: Option<String>,
}

/// One session of an account, as `GET /api/v1/account/sessions` lists it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Listed {
    /// What ends it.
    pub id: String,
    /// What it is, in a few plain words ([`device_of`]).
    pub device: String,
    /// The address it was made from.
    pub made_from: Option<String>,
    /// The address it was last used from.
    pub used_from: Option<String>,
    /// When it was made.
    pub made_unix: i64,
    /// When it was last used.
    pub used_unix: i64,
    /// `password` or `certificate`.
    pub by: String,
    /// When it ends unless used again.
    pub ends_unix: Option<i64>,
}

/// What the directory last said of one of its accounts, as this process holds it.
#[derive(Debug, Clone, Default)]
struct Answered {
    /// Who it is; `None` once disabled or gone.
    who: Option<Who>,
    /// When it last answered; `None` while it never did.
    at: Option<i64>,
    /// When it was last asked.
    asked: i64,
    /// Whether it is being asked now.
    asking: bool,
}

/// What the node's own thread writes, off the request.
enum Work {
    /// The session was used: its `seen`, and the address it was used from when noting it is due.
    Used {
        id: String,
        person: String,
        touch: bool,
        from: Option<(Option<String>, i64)>,
    },
    /// Ask the directory about this account again.
    Recheck(String),
    /// Answered once everything sent before it is done.
    Settled(SyncSender<()>),
}

/// What the node's thread and its requests share.
struct Shared {
    access: Arc<Access>,
    sessions: RwLock<Arc<Sessions>>,
    notes: DbTable<Note>,
    clock: RwLock<Clock>,
    directory: Mutex<BTreeMap<String, Answered>>,
}

/// The node's sign-ins: sessions in the catalog, their notes, and what the directory last said.
pub struct SignIns {
    shared: Arc<Shared>,
    table: DbTable<SessionRecord>,
    lasting: Mutex<Lasting>,
    /// When each session's use was last sent to be noted, in this process.
    noted: Mutex<BTreeMap<String, i64>>,
    work: Mutex<Option<Sender<Work>>>,
}

impl core::fmt::Debug for SignIns {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("SignIns")
            .field("lasting", &*unpoisoned(self.lasting.lock()))
            .finish_non_exhaustive()
    }
}

fn unpoisoned<T>(r: Result<T, PoisonError<T>>) -> T {
    r.unwrap_or_else(PoisonError::into_inner)
}

fn unavailable(e: &impl core::fmt::Display) -> ApiError {
    eprintln!("areyto: the sign-ins could not be read: {e}");
    ApiError::Unavailable("the sign-ins could not be read; try again later".to_string())
}

fn sessions_over(table: &DbTable<SessionRecord>, lasting: Lasting, clock: &Clock) -> Sessions {
    let clock = Arc::clone(clock);
    Sessions::new(Arc::new(table.clone()), lasting.limits())
        // Limits are never 0 and never both none: `Lasting::limits` sees to it.
        .expect("the limits are valid")
        .clock(move || clock())
}

impl SignIns {
    /// The sign-ins of `access`'s catalog, lasting as [`Lasting::default`] says until [`SignIns::set_lasting`].
    pub fn new(access: Arc<Access>) -> SignIns {
        let (table, notes) = access.sign_in_tables();
        let clock = system_clock();
        let lasting = Lasting::default();
        let sessions = sessions_over(&table, lasting, &clock);
        SignIns {
            shared: Arc::new(Shared {
                access,
                sessions: RwLock::new(Arc::new(sessions)),
                notes,
                clock: RwLock::new(clock),
                directory: Mutex::new(BTreeMap::new()),
            }),
            table,
            lasting: Mutex::new(lasting),
            noted: Mutex::new(BTreeMap::new()),
            work: Mutex::new(None),
        }
    }

    fn sessions(&self) -> Arc<Sessions> {
        Arc::clone(&*unpoisoned(self.shared.sessions.read()))
    }

    fn rebuild(&self) {
        let lasting = *unpoisoned(self.lasting.lock());
        let clock = self.clock();
        *unpoisoned(self.shared.sessions.write()) =
            Arc::new(sessions_over(&self.table, lasting, &clock));
    }

    /// How long sign-ins last; set when the node starts, before any is checked.
    pub fn set_lasting(&self, lasting: Lasting) {
        *unpoisoned(self.lasting.lock()) = lasting;
        self.rebuild();
    }

    /// How long sign-ins last.
    pub fn lasting(&self) -> Lasting {
        *unpoisoned(self.lasting.lock())
    }

    /// The clock sign-ins are judged by.
    pub fn clock(&self) -> Clock {
        Arc::clone(&*unpoisoned(self.shared.clock.read()))
    }

    /// Judges sign-ins by `clock` from now on: a test's, which it moves itself.
    pub fn set_clock(&self, clock: Clock) {
        *unpoisoned(self.shared.clock.write()) = clock;
        self.rebuild();
    }

    fn now(&self) -> i64 {
        (self.clock())()
    }

    /// Sends `work` to the node's thread, started on first use; it ends when this value goes.
    fn send(&self, work: Work) {
        let mut sender = unpoisoned(self.work.lock());
        let sender = sender.get_or_insert_with(|| {
            let (sender, receiver) = channel();
            let shared = Arc::clone(&self.shared);
            let started = std::thread::Builder::new()
                .name("areyto-sign-ins".to_owned())
                .spawn(move || work_on(&shared, &receiver));
            if let Err(e) = started {
                eprintln!("areyto: the sign-ins' thread did not start: {e}");
            }
            sender
        });
        // A thread that is gone writes nothing: each write is only a use or a recheck, asked again later.
        let _ = sender.send(work);
    }

    /// Waits until everything requests left to write so far is written: for a test, or a process about to stop.
    pub fn settle(&self) {
        let (done, wait) = sync_channel(1);
        self.send(Work::Settled(done));
        let _ = wait.recv_timeout(Duration::from_secs(60));
    }

    /// A new sign-in: its token, given out once, and how long it lasts unless used.
    ///
    /// # Errors
    ///
    /// [`ApiError::Unavailable`] when it cannot be kept.
    pub fn make(&self, made: &Made<'_>) -> Result<(String, SignIn), ApiError> {
        let now = self.now();
        let mut marks = Marks::default().origin(device_of(made.agent));
        let steps = vec![Factor {
            method: made.proof.method().to_owned(),
            person: Some(made.who.person.clone()),
            ..Factor::default()
        }];
        match made.proof {
            Proof::Password => marks = marks.password_at(now),
            Proof::Certificate(fingerprint) | Proof::Named(fingerprint) => {
                marks = marks
                    .certificate(fingerprint.clone())
                    .certificate_pinned(matches!(made.proof, Proof::Certificate(_)));
            }
        }
        let signed = SignedIn::new(&made.who.person, steps)
            .name(&made.who.name)
            .marks(marks)
            .program(!made.page);
        let sessions = self.sessions();
        // What it ended to make room needs nothing here: a ticket asks whether its session stands, and `tidy`
        // forgets the notes.
        let Issued {
            token,
            session,
            trim_error,
            ..
        } = sessions.issue(signed).map_err(|e| unavailable(&e))?;
        if let Some(why) = trim_error {
            eprintln!("areyto: older sign-ins past the most were not ended: {why}");
        }
        let note = Note {
            session: session.id.clone(),
            person: made.who.person.clone(),
            made_from: made.from.clone(),
            used_from: made.from.clone(),
            used_unix: Some(now),
            certificate_until: made.certificate_until,
        };
        if let Err(e) = self.shared.notes.put(note) {
            // A session without its note would outlive its certificate: it is ended again.
            let _ = sessions.end(&token);
            return Err(unavailable(&e));
        }
        self.tidy(&made.who.person);
        let ends = ends_with(
            session.until.into_iter().chain(made.certificate_until),
            self.lasting().idle.map(|idle| add(now, idle)),
        );
        Ok((
            token,
            SignIn {
                person: made.who.person.clone(),
                proof: made.proof.clone(),
                session: session.id,
                left: left(ends, now),
                until: session
                    .until
                    .into_iter()
                    .chain(made.certificate_until)
                    .min(),
            },
        ))
    }

    /// Forgets the notes of `person`'s sessions that are gone: trimmed, run out or ended elsewhere.
    fn tidy(&self, person: &str) {
        let Ok(notes) = self.shared.notes.of_account(person) else {
            return;
        };
        for note in notes {
            if matches!(self.table.get(&note.session), Ok(None)) {
                let _ = self.shared.notes.remove(&note.session);
            }
        }
    }

    /// The session `token` is, standing, and the note kept beside it: `Ok(None)` when it is no session, has ended or
    /// run out. Writes nothing.
    ///
    /// # Errors
    ///
    /// [`ApiError::Unavailable`] when the sessions cannot be read.
    pub fn check(&self, token: &str) -> Result<Option<(StandingSession, Option<Note>)>, ApiError> {
        let Checked::Stands(standing) =
            self.sessions().check(token).map_err(|e| unavailable(&e))?
        else {
            return Ok(None);
        };
        self.with_note(standing).map(Some)
    }

    /// The session named `id` by what the node itself signed (a stream ticket), standing: never an id a request
    /// merely claims.
    ///
    /// # Errors
    ///
    /// As [`SignIns::check`].
    pub fn standing(&self, id: &str) -> Result<Option<(StandingSession, Option<Note>)>, ApiError> {
        let Checked::Stands(standing) =
            self.sessions().standing(id).map_err(|e| unavailable(&e))?
        else {
            return Ok(None);
        };
        self.with_note(standing).map(Some)
    }

    fn with_note(
        &self,
        standing: StandingSession,
    ) -> Result<(StandingSession, Option<Note>), ApiError> {
        // Only a certificate's sign-in needs its note on a request: when the certificate ends.
        if standing.marks().certificate.is_none() {
            return Ok((standing, None));
        }
        let note = self
            .shared
            .notes
            .get(standing.id())
            .map_err(|e| unavailable(&e))?;
        Ok((standing, note))
    }

    /// What `standing` is as a sign-in, when it stands now: a certificate's ends with the certificate.
    pub fn sign_in(&self, standing: &StandingSession, note: Option<&Note>) -> Option<SignIn> {
        let now = self.now();
        let marks = standing.marks();
        let proof = match &marks.certificate {
            Some(fingerprint) if marks.certificate_pinned == Some(false) => {
                Proof::Named(fingerprint.clone())
            }
            Some(fingerprint) => Proof::Certificate(fingerprint.clone()),
            None => Proof::Password,
        };
        let certificate_until = match &proof {
            // A certificate's sign-in whose note is gone cannot say when it ends: it has.
            Proof::Certificate(_) | Proof::Named(_) => Some(note?.certificate_until?),
            Proof::Password => None,
        };
        if certificate_until.is_some_and(|until| until <= now) {
            return None;
        }
        let ends = ends_with(standing.ends().into_iter().chain(certificate_until), None);
        // Without an idle limit its end never moves; with one, the fixed end is not known without reading more.
        let fixed = standing.ends().filter(|_| self.lasting().idle.is_none());
        let until = fixed.into_iter().chain(certificate_until).min();
        Some(SignIn {
            person: standing.person().to_owned(),
            proof,
            session: standing.id().to_owned(),
            left: left(ends, now),
            until,
        })
    }

    /// Notes that `standing` was used from `from`, off the request: its `seen` when due, its address at most every
    /// [`USE_NOTED`].
    pub fn used(&self, standing: &StandingSession, from: Option<String>) {
        let now = self.now();
        let touch = standing.is_due();
        let due = {
            let mut noted = unpoisoned(self.noted.lock());
            let due = noted
                .get(standing.id())
                .is_none_or(|at| now.saturating_sub(*at) >= secs(USE_NOTED));
            if due {
                noted.insert(standing.id().to_owned(), now);
            }
            due
        };
        if touch || due {
            self.send(Work::Used {
                id: standing.id().to_owned(),
                person: standing.person().to_owned(),
                touch,
                from: due.then_some((from, now)),
            });
        }
    }

    /// Ends the session `token` is; whether there was one.
    ///
    /// # Errors
    ///
    /// [`ApiError::Unavailable`] when the sessions cannot be read or written.
    pub fn end(&self, token: &str) -> Result<bool, ApiError> {
        self.sessions().end(token).map_err(|e| unavailable(&e))
    }

    /// Ends `person`'s session `id`; whether it was theirs and there.
    ///
    /// # Errors
    ///
    /// As [`SignIns::end`].
    pub fn end_id(&self, person: &str, id: &str) -> Result<bool, ApiError> {
        let ended = self
            .sessions()
            .end_id(person, id)
            .map_err(|e| unavailable(&e))?;
        if ended {
            let _ = self.shared.notes.remove(id);
        }
        Ok(ended)
    }

    /// Ends every session of `person`, but `keep` when given; how many went.
    ///
    /// # Errors
    ///
    /// As [`SignIns::end`].
    pub fn end_all(&self, person: &str, keep: Option<&str>) -> Result<usize, ApiError> {
        let which = keep.map_or(Which::Every, Which::EveryBut);
        let ended = self
            .sessions()
            .end_all(person, which)
            .map_err(|e| unavailable(&e))?;
        self.tidy(person);
        Ok(ended)
    }

    /// `person`'s sessions, the one unused longest last.
    ///
    /// # Errors
    ///
    /// As [`SignIns::end`].
    pub fn list(&self, person: &str) -> Result<Vec<Listed>, ApiError> {
        let sessions: Vec<Session> = self.sessions().list(person).map_err(|e| unavailable(&e))?;
        let notes: BTreeMap<String, Note> = self
            .shared
            .notes
            .of_account(person)
            .map_err(|e| unavailable(&e))?
            .into_iter()
            .map(|note| (note.session.clone(), note))
            .collect();
        let now = self.now();
        let idle = self.lasting().idle;
        let mut listed: Vec<Listed> = sessions
            .into_iter()
            .filter_map(|session| {
                let note = notes.get(&session.id);
                let certificate = session.signed_in.marks.certificate.is_some();
                let certificate_until = note.and_then(|note| note.certificate_until);
                if certificate && certificate_until.is_none_or(|until| until <= now) {
                    return None;
                }
                let used_unix = note
                    .and_then(|note| note.used_unix)
                    .map_or(session.seen, |noted| noted.max(session.seen));
                let ends = ends_with(
                    session.until.into_iter().chain(certificate_until),
                    idle.map(|idle| add(session.seen, idle)),
                );
                Some(Listed {
                    id: session.id,
                    device: session
                        .signed_in
                        .marks
                        .origin
                        .as_deref()
                        .map_or_else(|| device_of(None), bounded),
                    made_from: note.and_then(|note| note.made_from.clone()),
                    used_from: note.and_then(|note| note.used_from.clone()),
                    made_unix: session.issued,
                    used_unix,
                    by: if certificate {
                        methods::CERTIFICATE
                    } else {
                        methods::PASSWORD
                    }
                    .to_owned(),
                    ends_unix: ends,
                })
            })
            .collect();
        listed.sort_by(|a, b| b.used_unix.cmp(&a.used_unix).then(a.id.cmp(&b.id)));
        Ok(listed)
    }

    /// The directory's accounts signed in now, as it last answered: the only ones of its this node can name.
    ///
    /// # Errors
    ///
    /// [`ApiError::Unavailable`] when the sign-ins cannot be read.
    pub fn directory_signed_in(&self) -> Result<Vec<Who>, ApiError> {
        let records = self.table.load().map_err(|e| unavailable(&e))?.records;
        let people: BTreeSet<String> = records
            .iter()
            .filter_map(|record| record.account())
            .filter(|person| Access::of_directory(person))
            .map(|person| person.into_owned())
            .collect();
        let mut signed_in = Vec::new();
        for person in people {
            if self.list(&person)?.is_empty() {
                continue;
            }
            // One the directory is silent about is left out until it answers.
            if let Ok(Some(who)) = self.who(&person) {
                signed_in.push(who);
            }
        }
        Ok(signed_in)
    }

    /// Who the account with id `person` is now. An account here is read again at each request; one of the directory's
    /// is asked again at most every [`RECHECK`], off the request once this process has an answer, and stands on its
    /// last answer for up to [`SILENT_MOST`] while the directory does not answer. `Ok(None)` once it is removed or
    /// disabled; every session of a directory's account found so is ended.
    ///
    /// # Errors
    ///
    /// [`ApiError::Unavailable`] when the accounts cannot be read, or the directory has not answered for too long.
    pub fn who(&self, person: &str) -> Result<Option<Who>, ApiError> {
        if !Access::of_directory(person) {
            return self
                .shared
                .access
                .by_person(person)
                .map_err(|e| unasked(&e));
        }
        let now = self.now();
        let mut directory = unpoisoned(self.shared.directory.lock());
        let Some(held) = directory.get_mut(person) else {
            drop(directory);
            return asked(&self.shared, person, now).ok_or_else(silent);
        };
        // Answered from what is held; a recheck that is due changes the answers of later requests.
        let answer = match (&held.who, held.at) {
            (None, Some(_)) => Ok(None),
            (Some(who), Some(at)) if now.saturating_sub(at) < secs(SILENT_MOST) => {
                Ok(Some(who.clone()))
            }
            _ => Err(silent()),
        };
        let wait = if held.at.is_some() {
            secs(RECHECK)
        } else {
            UNANSWERED_RETRY
        };
        let due = !held.asking && now.saturating_sub(held.asked) >= wait;
        if due {
            held.asking = true;
            held.asked = now;
        }
        drop(directory);
        if due {
            self.send(Work::Recheck(person.to_owned()));
        }
        answer
    }

    /// What the directory answered a sign-in with just now: the answer a later request stands on.
    pub fn answered(&self, who: &Who) {
        if !Access::of_directory(&who.person) {
            return;
        }
        let now = self.now();
        unpoisoned(self.shared.directory.lock()).insert(
            who.person.clone(),
            Answered {
                who: Some(who.clone()),
                at: Some(now),
                asked: now,
                asking: false,
            },
        );
    }
}

/// Accounts that could not be read: "could not find out", never a refusal.
fn unasked(e: &AccessError) -> ApiError {
    eprintln!("areyto: who asks could not be found out: {e}");
    ApiError::Unavailable("the accounts could not be read; try again later".to_string())
}

fn silent() -> ApiError {
    ApiError::Unavailable("the directory has not answered; try again later".to_string())
}

/// Asks the directory about `person` now and keeps its answer: `None` when it did not answer. An account it no longer
/// has, or has disabled, loses every session.
fn asked(shared: &Shared, person: &str, now: i64) -> Option<Option<Who>> {
    let answer = shared.access.by_person(person);
    let mut directory = unpoisoned(shared.directory.lock());
    let held = directory.entry(person.to_owned()).or_default();
    held.asking = false;
    held.asked = now;
    match answer {
        Ok(found) => {
            held.who.clone_from(&found);
            held.at = Some(now);
            drop(directory);
            if found.is_none() {
                end_every(shared, person);
            }
            Some(found)
        }
        Err(e) => {
            eprintln!("areyto: the directory did not answer about an account: {e}");
            None
        }
    }
}

/// Ends every session of `person` and forgets their notes; a failure is logged, and the next request tries again.
fn end_every(shared: &Shared, person: &str) {
    let sessions = Arc::clone(&*unpoisoned(shared.sessions.read()));
    if let Err(e) = sessions.end_all(person, Which::Every) {
        eprintln!("areyto: the sessions of a gone account were not ended: {e}");
    }
    let _ = shared.notes.remove_account(person);
}

/// The node's thread: writes what requests left, in order, until the node goes.
fn work_on(shared: &Shared, receiver: &Receiver<Work>) {
    while let Ok(work) = receiver.recv() {
        match work {
            Work::Used {
                id,
                person,
                touch,
                from,
            } => {
                let sessions = Arc::clone(&*unpoisoned(shared.sessions.read()));
                if touch && let Err(e) = sessions.touch(&id, &person) {
                    eprintln!("areyto: a sign-in's use was not written: {e}");
                }
                if let Some((from, at)) = from {
                    noted(shared, &id, from, at);
                }
            }
            Work::Recheck(person) => {
                let clock = Arc::clone(&*unpoisoned(shared.clock.read()));
                let now = clock();
                asked(shared, &person, now);
            }
            Work::Settled(done) => {
                let _ = done.send(());
            }
        }
    }
}

/// Writes where and when session `id` was last used, into a note that is there: one never made is not made now.
fn noted(shared: &Shared, id: &str, from: Option<String>, at: i64) {
    let written = shared.notes.update_one(id, &mut |held| {
        let Some(held) = held else {
            return Ok(None);
        };
        if held.used_unix.is_some_and(|used| used >= at) && held.used_from == from {
            return Ok(None);
        }
        let mut note = held.clone();
        note.used_unix = Some(note.used_unix.map_or(at, |used| used.max(at)));
        if from.is_some() {
            note.used_from.clone_from(&from);
        }
        Ok(Some(note))
    });
    if let Err(e) = written {
        eprintln!("areyto: where a sign-in was used was not written: {e}");
    }
}

fn secs(d: Duration) -> i64 {
    i64::try_from(d.as_secs()).unwrap_or(i64::MAX)
}

fn add(at: i64, d: Duration) -> i64 {
    at.saturating_add(secs(d))
}

/// The earliest of `fixed` and `idle`: when a sign-in ends unless used again.
fn ends_with(fixed: impl Iterator<Item = i64>, idle: Option<i64>) -> Option<i64> {
    fixed.chain(idle).min()
}

fn left(ends: Option<i64>, now: i64) -> Duration {
    ends.map_or(Duration::ZERO, |ends| {
        Duration::from_secs(u64::try_from(ends.saturating_sub(now)).unwrap_or(0))
    })
}

/// `text` cut to [`DEVICE_MOST`] characters, controls taken out: a device's words as kept.
fn bounded(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control())
        .take(DEVICE_MOST)
        .collect()
}

/// What a `User-Agent` says the device is, in the few words a person knows it by ("Chrome on Windows"): only words of
/// this list, whatever the text holds, so nothing of it reaches a page as it came.
pub fn device_of(agent: Option<&str>) -> String {
    let Some(agent) = agent.filter(|agent| !agent.trim().is_empty()) else {
        return "Unknown device".to_owned();
    };
    let has = |word: &str| agent.contains(word);
    let browser = if has("Edg/") || has("EdgA/") || has("EdgiOS/") {
        Some("Edge")
    } else if has("OPR/") || has("Opera") {
        Some("Opera")
    } else if has("SamsungBrowser/") {
        Some("Samsung Internet")
    } else if has("Firefox/") || has("FxiOS/") {
        Some("Firefox")
    } else if has("Chrome/") || has("CriOS/") || has("Chromium/") {
        Some("Chrome")
    } else if has("Safari/") && has("Version/") {
        Some("Safari")
    } else if has("Dart/") {
        Some("The areyto app")
    } else if has("curl/") {
        Some("curl")
    } else {
        None
    };
    let system = if has("Windows") {
        Some("Windows")
    } else if has("iPhone") {
        Some("iPhone")
    } else if has("iPad") {
        Some("iPad")
    } else if has("Android") {
        Some("Android")
    } else if has("CrOS") {
        Some("ChromeOS")
    } else if has("Mac OS X") || has("Macintosh") {
        Some("macOS")
    } else if has("Linux") || has("X11") {
        Some("Linux")
    } else {
        None
    };
    match (browser, system) {
        (Some(browser), Some(system)) => format!("{browser} on {system}"),
        (Some(browser), None) => browser.to_owned(),
        (None, Some(system)) => format!("A browser on {system}"),
        (None, None) => "Unknown device".to_owned(),
    }
}

#[cfg(test)]
mod tests {
    use super::device_of;

    #[test]
    fn a_device_is_named_by_its_browser_and_system_in_words_of_its_own() {
        let chrome = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) \
                      Chrome/131.0.0.0 Safari/537.36";
        assert_eq!(device_of(Some(chrome)), "Chrome on Windows");
        let safari = "Mozilla/5.0 (iPhone; CPU iPhone OS 18_1 like Mac OS X) AppleWebKit/605.1.15 (KHTML, like \
                      Gecko) Version/18.1 Mobile/15E148 Safari/604.1";
        assert_eq!(device_of(Some(safari)), "Safari on iPhone");
        let firefox = "Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0";
        assert_eq!(device_of(Some(firefox)), "Firefox on Linux");
        let edge = "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) \
                    Chrome/131.0.0.0 Safari/537.36 Edg/131.0.0.0";
        assert_eq!(device_of(Some(edge)), "Edge on macOS");
        assert_eq!(
            device_of(Some("<script>alert(1)</script>")),
            "Unknown device"
        );
        assert_eq!(device_of(None), "Unknown device");
        assert_eq!(device_of(Some("curl/8.5.0")), "curl");
    }
}
