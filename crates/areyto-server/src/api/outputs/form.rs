//! A job's forms: an item in a format, chosen as `/content` chooses it and made behind whoever is watching.

extern crate alloc;

use alloc::sync::Arc;
use core::sync::atomic::{AtomicU64, Ordering};
use core::time::Duration;
use std::time::Instant;

use areyto_api::guatiao::Status;
use areyto_api::guatiao::library::{Object, ProviderError};
use areyto_api::guatiao::{FromValue, Map, Value};
use areyto_api::kinds::output::{Wanted, given};
use areyto_api::{ByteStream, error};
use areyto_core::forms::{Forms, Subject};
use axum::extract::RawQuery;
use axum::http::{HeaderMap, Method, StatusCode};
use cibucan::outlet::Listing;

use super::{
    Answer, ApiError, Chosen, Input, Job, Offered, Path, PieceRequest, Query, RequestListing,
    Shared, State, Viewer, as_text, atom, blocking, chosen, digest, input_of, item_id, known,
    listed, plainly, query, query_ask, stream_answer, takes, unit_of,
};
use crate::drawing::Drawing;
use crate::error::Refusal;
use crate::negotiate::answer_with;
use crate::node::Built;
use crate::output;

/// How long a job waits for its turn behind whoever is watching before it is left for later.
const TURN: Duration = Duration::from_secs(20);
/// How often a job asks a busy making again.
const AGAIN: Duration = Duration::from_millis(200);

/// Numbers the jobs that watch a making.
static JOBS: AtomicU64 = AtomicU64::new(0);

/// The forms this node makes for jobs.
pub(crate) struct NodeForms {
    built: Arc<Built>,
    state: Option<Arc<output::State>>,
    drawing: Arc<Drawing>,
}

impl NodeForms {
    pub(crate) fn new(
        built: Arc<Built>,
        state: Option<Arc<output::State>>,
        drawing: Arc<Drawing>,
    ) -> NodeForms {
        NodeForms {
            built,
            state,
            drawing,
        }
    }
}

impl core::fmt::Debug for NodeForms {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("NodeForms").finish_non_exhaustive()
    }
}

/// A failure that is not the chooser's: `not_found` would say that nothing makes the form.
fn failed(why: ProviderError) -> ProviderError {
    if error::is_not_found(&why) {
        error::gone(why.message())
    } else {
        why
    }
}

fn refused(why: ApiError) -> ProviderError {
    match why {
        ApiError::BadRequest(why) => error::bad_value(&why),
        ApiError::Busy(seconds) => error::busy_for(seconds, &why.to_string()),
        other => error::refused(&other.to_string()),
    }
}

impl Forms for NodeForms {
    fn form(
        &self,
        of: &Subject,
        format: &str,
        options: &Map,
    ) -> Result<Object<dyn ByteStream>, ProviderError> {
        let mut query = Query {
            format: Some(format.to_string()),
            ..Query::default()
        };
        for option in options {
            match option.key() {
                "output" => query.output = Some(as_text(option.value())),
                "unit" => {
                    query.unit = Some(
                        u64::from_value(option.value())
                            .map_err(|_| error::bad_value("a unit is a number from 0"))?,
                    );
                }
                name => query
                    .fields
                    .push((name.to_string(), as_text(option.value()))),
            }
        }
        let takes = takes(Some(format), &HeaderMap::new());
        let infos: Vec<_> = self
            .built
            .assembled
            .outputs
            .iter()
            .map(|(info, _)| info.clone())
            .collect();
        let ask = query_ask(&query, &takes, &infos).map_err(refused)?;
        let input = input_of(&self.built, of);
        if plainly(&query, &of.item, &takes) {
            return input.bytes(0).map_err(failed);
        }
        let state = self.state.as_deref();
        let (mut failure, mut why) = (None, Vec::new());
        let chosen = chosen(
            state,
            &self.built,
            &of.item,
            &input,
            (&query, &takes, &ask),
            true,
            &mut failure,
            &mut why,
        )
        .map_err(refused)?;
        match chosen {
            Chosen::Original => input.bytes(0).map_err(failed),
            Chosen::Output(offered) if offered.outlet.is_some() => {
                self.pieced(of, &input, *offered).map_err(failed)
            }
            Chosen::Output(offered) => self
                .whole(&input, *offered, query.unit, ask.options)
                .map_err(failed),
            // Engines still being asked offer nothing yet.
            Chosen::Missing if !self.built.output_engines.ready() => Err(error::busy_for(
                1,
                "the converters are still being asked what they do",
            )),
            Chosen::Missing => Err(failure.map_or_else(
                || {
                    let mut said = format!("nothing makes `{format}` of this item");
                    if !why.is_empty() {
                        said = format!("{said}: {}", why.join("; "));
                    }
                    error::not_found(&said)
                },
                failed,
            )),
        }
    }
}

impl NodeForms {
    /// A form given whole or as one unit, opened as `/content` opens it.
    fn whole(
        &self,
        input: &Input,
        offered: Offered,
        unit: Option<u64>,
        options: Map,
    ) -> Result<Object<dyn ByteStream>, ProviderError> {
        let (_, provider) = self
            .built
            .assembled
            .outputs
            .iter()
            .find(|(info, _)| info.id == offered.provider)
            .ok_or_else(|| error::internal("an offer of no output"))?;
        let state = self.state.as_deref();
        let unit = unit_of(&offered, unit);
        let asker = self.state.as_ref().map(|state| state.behind());
        let lent = input.lent_for_unit(&self.built, state, &offered.provider, asker);
        let turn =
            if offered.offer.given == given::UNITS {
                let turn = self.drawing.turn_behind(TURN);
                Some(turn.ok_or_else(|| {
                    error::busy_for(5, "the node is drawing for whoever is watching")
                })?)
            } else {
                None
            };
        let wanted = Wanted {
            unit,
            key: offered.offer.key,
            options,
        };
        let source = provider.open(input.item.clone(), wanted, lent);
        drop(turn);
        source
    }

    /// A form given in pieces, read as they are made: the first rendition listed, its start and then each piece.
    fn pieced(
        &self,
        of: &Subject,
        input: &Input,
        offered: Offered,
    ) -> Result<Object<dyn ByteStream>, ProviderError> {
        let state = self
            .state
            .clone()
            .filter(|state| state.enabled)
            .ok_or_else(|| error::internal("an offer in pieces from a node that makes none"))?;
        let (_, output) = self
            .built
            .assembled
            .outputs
            .iter()
            .find(|(info, _)| info.id == offered.provider)
            .ok_or_else(|| error::internal("an offer of no output"))?;
        let (provider, key) = (offered.provider, offered.offer.key);
        let lent = input.lent(&self.built, Some(&state), &provider);
        let mut listing = RequestListing(Arc::new(std::sync::Mutex::new(output.listing(
            input.item.clone(),
            key.clone(),
            lent,
        )?)));
        let rendition = listing
            .item()?
            .renditions
            .into_iter()
            .next()
            .ok_or_else(|| error::internal("the listing has no rendition"))?;
        let pieces = listed(&mut listing, &rendition.id).map_err(refused)?;
        let job = Job {
            cache_key: digest(&[&input.stamp, &provider, &key, &rendition.id]),
            group: digest(&[&input.stamp, &provider, &key]),
            beside: rendition.beside,
            lent: input.lender(&self.built, Some(&state), &provider),
            provider,
            output: Arc::clone(output),
            item: input.item.clone(),
            key,
            rendition: rendition.id,
            pieces,
            varies: offered.offer.varies,
        };
        // Its own name: two jobs reading one item move nobody but themselves.
        let who = format!("job:{}", JOBS.fetch_add(1, Ordering::Relaxed));
        let viewer = Viewer {
            owner: who.clone(),
            who,
            item: of.item.id.clone(),
            behind: true,
        };
        Ok(Pieced {
            state,
            job,
            viewer,
            next: None,
            held: Vec::new(),
            at: 0,
        }
        .into_object())
    }
}

/// An item made in pieces, read as one stream. Its making ends when it is dropped.
struct Pieced {
    state: Arc<output::State>,
    job: Job,
    viewer: Viewer,
    /// The piece read next; `None` before the start.
    next: Option<usize>,
    held: Vec<u8>,
    at: usize,
}

impl ByteStream for Pieced {
    fn read(&mut self, dst: &mut [u8]) -> Result<i64, ProviderError> {
        let mut until = Instant::now() + TURN;
        while self.at == self.held.len() {
            let request = match self.next {
                None => PieceRequest::Start,
                Some(at) if at < self.job.pieces.len() => PieceRequest::Piece(at),
                Some(_) => return Ok(0),
            };
            let made =
                self.state
                    .makings
                    .get(self.job.clone(), request, &self.viewer, Instant::now());
            match made {
                Ok(bytes) => {
                    (self.held, self.at) = (bytes, 0);
                }
                // A format with no start of its own.
                Err(ApiError::NotFound(_)) if self.next.is_none() => {
                    (self.held, self.at) = (Vec::new(), 0);
                }
                // Behind whoever watches: asked again while there is time.
                Err(ApiError::Busy(_)) if Instant::now() < until => {
                    std::thread::sleep(AGAIN);
                    continue;
                }
                Err(why) => return Err(refused(why)),
            }
            until = Instant::now() + TURN;
            self.next = Some(self.next.map_or(0, |at| at + 1));
        }
        let read = dst.len().min(self.held.len() - self.at);
        dst[..read].copy_from_slice(&self.held[self.at..self.at + read]);
        self.at += read;
        Ok(read as i64)
    }

    fn size(&mut self) -> Result<i64, ProviderError> {
        Ok(-1)
    }
}

impl Drop for Pieced {
    fn drop(&mut self) {
        self.state.makings.leave(&self.viewer.who);
    }
}

/// `GET /api/v1/items/{ref}/form?format=&ticket=`: a job's form, for a worker elsewhere. The ticket opens that one
/// format of that one item; the other parameters are its options.
pub(super) async fn route(
    State(node): State<Shared>,
    Path(id): Path<String>,
    RawQuery(params): RawQuery,
    method: Method,
) -> Answer {
    let id = item_id(&id)?;
    let asked = query(params.as_deref())?;
    let made = blocking(move || {
        let format = asked
            .format
            .ok_or_else(|| ApiError::BadRequest("a form is asked in a format".to_string()))?;
        let scope = super::super::form_scope(&id, &format);
        asked
            .ticket
            .as_deref()
            .filter(|token| atom(token, 2048))
            .map(|token| node.check_ticket(token, &scope))
            .transpose()?
            .flatten()
            .ok_or(ApiError::Unauthorized)?;
        let mut options = Map::new();
        for (name, text) in &asked.fields {
            options.set(name, Value::from(text.as_str()));
        }
        if let Some(output) = &asked.output {
            options.set("output", Value::from(output.as_str()));
        }
        if let Some(unit) = asked.unit {
            options.set("unit", Value::from(unit));
        }
        let item = known(&node, &id)?;
        let subject = Subject::read(&*node.store(), &item)?;
        let made = node
            .forms()
            .form(&subject, &format, &options)
            .and_then(|mut source| Begun::read(&mut *source).map(|begun| (source, begun)));
        match made {
            Ok((source, (size, first))) => Ok(Ok((
                Begun {
                    first,
                    at: 0,
                    rest: source,
                }
                .into_object(),
                size,
                format,
            ))),
            Err(why) => Ok(Err(why)),
        }
    })
    .await?;
    match made {
        Ok((source, size, format)) => stream_answer(
            source,
            size,
            Some(&format),
            &HeaderMap::new(),
            method == Method::HEAD,
        ),
        Err(why) if error::is_not_found(&why) => {
            let status = StatusCode::NOT_FOUND;
            Ok(answer_with(
                status,
                Refusal::of_status(status, why.message().to_string()),
            ))
        }
        Err(why) if error::is_busy(&why) => {
            Err(ApiError::Busy(error::retry_after(&why).unwrap_or(60)))
        }
        Err(why) if why.status == Status::GUATIAO_ERR_BAD_VALUE => {
            Err(ApiError::BadRequest(why.message().to_string()))
        }
        Err(why) => Err(ApiError::Provider(why.message().to_string())),
    }
}

/// A stream with its first bytes already read, so that a making that cannot start is answered as that.
struct Begun {
    first: Vec<u8>,
    at: usize,
    rest: Object<dyn ByteStream>,
}

impl Begun {
    /// The stream's size and first bytes.
    fn read(source: &mut dyn ByteStream) -> Result<(i64, Vec<u8>), ProviderError> {
        let size = source.size().unwrap_or(-1);
        let mut first = vec![0; 64 * 1024];
        let read = source.read(&mut first)?;
        first.truncate(usize::try_from(read).unwrap_or_default());
        Ok((size, first))
    }
}

impl ByteStream for Begun {
    fn read(&mut self, dst: &mut [u8]) -> Result<i64, ProviderError> {
        if self.at == self.first.len() {
            return self.rest.read(dst);
        }
        let read = dst.len().min(self.first.len() - self.at);
        dst[..read].copy_from_slice(&self.first[self.at..self.at + read]);
        self.at += read;
        Ok(read as i64)
    }

    fn size(&mut self) -> Result<i64, ProviderError> {
        ByteStream::size(&mut *self.rest)
    }
}
