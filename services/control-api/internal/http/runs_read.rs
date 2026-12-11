//! Read endpoints of a run (T052; FR-003, FR-007): `GET /v1/runs/{id}`,
//! `GET /v1/runs/{id}/output`, and the event stream `GET /v1/runs/{id}/events`.
//!
//! Source: `api/v1/main.tsp` (`Runs.get`, `Runs.output`, `Runs.events`), research.md R5 (SSE,
//! live fan-out with PostgreSQL `LISTEN`/`NOTIFY`), data-model.md ("Run", "OutputChunk").
//!
//! Every read runs as the configured owner: row-level security hides other owners' runs, so a
//! run of another owner looks the same as an unknown run.
//!
//! Event stream:
//! - `chunk` events: `id: <seq>`, data `{seq, text}`, in seq order, after `Last-Event-ID`.
//! - one `state` event with data `{state, failureReason?}` once the run is final; then the
//!   stream ends.
//! - While the run is running, the stream waits on the run's `NOTIFY` channel. It listens before
//!   each read, so a change between the read and the wait is not missed.
//!
//! Resume with `Last-Event-ID` (T078; US4-2, tests in `tests/contract/events_reconnect.rs`):
//! - A whole number `n`: the stream starts with seq `n + 1`. No duplicate and no gap.
//! - A whole number at or above the last seq, also above `i64`: no old chunk, only live events.
//! - Not a whole number (empty, text, negative, decimal): full replay from seq 1. Replay repeats
//!   text but loses none. The server never sends such an id, so only a hand-made client sends it.
//! - Whitespace around the id is ignored.
//! - The `state` event has no `id`. The client keeps the last chunk seq as its resume point, so a
//!   reconnect after the end gets the `state` event again. The client closes on `state`.
//! - No `retry:` field: no requirement asks for one; the client default delay applies.
//! - A store error ends the stream without a `state` event. The client reconnects and resumes.

use std::collections::VecDeque;
use std::convert::Infallible;
use std::num::IntErrorKind;
use std::sync::Arc;

use axum::Json;
use axum::extract::rejection::QueryRejection;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event, KeepAlive, Sse};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};

use super::runs::RunBody;
use super::{AppState, problem};
use crate::store::{RunListener, RunStore, StoreError, StoredChunk, StoredRun};

const NOT_FOUND_DETAIL: &str = "The run does not exist. Check the run id.";
const READ_FAILED_DETAIL: &str =
    "The run could not be read because of an internal error. Try again later.";

/// `GET /v1/runs/{id}`.
pub(crate) async fn get(State(state): State<Arc<AppState>>, Path(id): Path<String>) -> Response {
    match state.store.get(&state.config.owner_id, &id).await {
        Ok(Some(run)) => Json(RunBody::from(run)).into_response(),
        Ok(None) => problem(StatusCode::NOT_FOUND, NOT_FOUND_DETAIL),
        Err(e) => read_failed(&id, "reading the run failed", &e),
    }
}

/// Query of `GET /v1/runs/{id}/output`.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct OutputQuery {
    after_seq: Option<i64>,
}

/// Response body `OutputPage`.
#[derive(Debug, Serialize)]
struct OutputPage {
    items: Vec<ChunkBody>,
}

/// `OutputChunk`, also the data of a `chunk` event.
#[derive(Debug, Serialize)]
struct ChunkBody {
    seq: i64,
    text: String,
}

impl From<StoredChunk> for ChunkBody {
    fn from(chunk: StoredChunk) -> Self {
        Self {
            seq: i64::from(chunk.seq),
            text: chunk.text,
        }
    }
}

/// Data of a `state` event. `failureReason` is left out unless the run failed with a reason.
#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct StateBody<'a> {
    state: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    failure_reason: Option<&'a str>,
}

/// `GET /v1/runs/{id}/output`. An unknown run, or a run of another owner, has no output: `200`
/// with no items (the contract declares no `404` here). An `afterSeq` that is not a whole number:
/// `400` Problem, as declared in the contract.
pub(crate) async fn output(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    query: Result<Query<OutputQuery>, QueryRejection>,
) -> Response {
    let after_seq = match query {
        Ok(Query(OutputQuery { after_seq })) => after_seq.unwrap_or(0),
        Err(rejection) => {
            return problem(
                StatusCode::BAD_REQUEST,
                format!(
                    "The query parameter \"afterSeq\" must be a whole number: {}",
                    rejection.body_text()
                ),
            );
        }
    };
    match state
        .store
        .chunks_after(&state.config.owner_id, &id, after_seq)
        .await
    {
        Ok(chunks) => Json(OutputPage {
            items: chunks.into_iter().map(ChunkBody::from).collect(),
        })
        .into_response(),
        Err(e) => read_failed(&id, "reading the output failed", &e),
    }
}

/// `GET /v1/runs/{id}/events`. `404` if the run is unknown or of another owner: a client such as
/// `EventSource` then stops, while an empty stream would make it reconnect without end.
pub(crate) async fn events(
    State(state): State<Arc<AppState>>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Response {
    let owner_id = state.config.owner_id.clone();
    let run = match state.store.get(&owner_id, &id).await {
        Ok(Some(run)) => run,
        Ok(None) => return problem(StatusCode::NOT_FOUND, NOT_FOUND_DETAIL),
        Err(e) => return read_failed(&id, "reading the run failed", &e),
    };
    let after_seq = last_event_id(&headers);
    let stream = EventStream {
        store: state.store.clone(),
        owner_id,
        id: run.id.clone(),
        after_seq,
        // The first step reuses the run read above: a final run needs no listener.
        first: Some(run),
        listener: None,
        pending: VecDeque::new(),
        done: false,
    };
    let events = futures_util::stream::unfold(stream, |mut stream| async move {
        let event = stream.next().await?;
        Some((Ok::<_, Infallible>(event), stream))
    });
    Sse::new(events)
        .keep_alive(KeepAlive::default())
        .into_response()
}

/// The seq after which the stream starts: `Last-Event-ID` if it is a whole number, else 0.
/// A whole number above `i64` counts as `i64::MAX` ("after all"), like one above the seq range.
fn last_event_id(headers: &HeaderMap) -> i64 {
    let Some(value) = headers.get("last-event-id").and_then(|v| v.to_str().ok()) else {
        return 0;
    };
    match value.trim().parse::<i64>() {
        Ok(seq) => seq.max(0),
        Err(e) if *e.kind() == IntErrorKind::PosOverflow => i64::MAX,
        Err(_) => 0,
    }
}

/// State of one event stream.
struct EventStream {
    store: RunStore,
    owner_id: String,
    id: String,
    /// Highest seq sent (or skipped by `Last-Event-ID`).
    after_seq: i64,
    /// A run read just before the first step, if any.
    first: Option<StoredRun>,
    /// Opened when the run is seen running; `None` before.
    listener: Option<RunListener>,
    pending: VecDeque<Event>,
    /// The final `state` event is queued: end after the queue is empty.
    done: bool,
}

impl EventStream {
    /// The next event, or `None` to end the stream.
    async fn next(&mut self) -> Option<Event> {
        loop {
            if let Some(event) = self.pending.pop_front() {
                return Some(event);
            }
            if self.done {
                return None;
            }
            if let Err(e) = self.fill().await {
                // The client reconnects with `Last-Event-ID` and continues from there.
                tracing::error!(run_id = %self.id, error = %e, "the event stream failed");
                return None;
            }
        }
    }

    /// Queues the next events. Waits for a change if there is nothing new.
    async fn fill(&mut self) -> Result<(), StoreError> {
        loop {
            // Read the state first, then the chunks: a run that is final has all its chunks
            // stored (the store refuses chunks after a final state), so this read gets them all.
            let run = match self.first.take() {
                Some(run) => run,
                None => match self.store.get(&self.owner_id, &self.id).await? {
                    Some(run) => run,
                    None => {
                        self.done = true;
                        return Ok(());
                    }
                },
            };
            if !run.state.is_final() && self.listener.is_none() {
                // Listen first, then read again: a change after this point wakes the wait.
                self.listener = self.store.listen(&self.id).await?;
                continue;
            }
            let chunks = self
                .store
                .chunks_after(&self.owner_id, &self.id, self.after_seq)
                .await?;
            for chunk in chunks {
                self.after_seq = i64::from(chunk.seq);
                self.pending.push_back(chunk_event(chunk));
            }
            if run.state.is_final() {
                self.pending.push_back(state_event(&run));
                self.done = true;
                return Ok(());
            }
            if !self.pending.is_empty() {
                return Ok(());
            }
            match self.listener.as_mut() {
                Some(listener) => listener.changed().await?,
                None => {
                    self.done = true;
                    return Ok(());
                }
            }
        }
    }
}

fn chunk_event(chunk: StoredChunk) -> Event {
    let seq = chunk.seq;
    let data = serde_json::to_string(&ChunkBody::from(chunk)).expect("a chunk serializes");
    Event::default()
        .event("chunk")
        .id(seq.to_string())
        .data(data)
}

fn state_event(run: &StoredRun) -> Event {
    let body = StateBody {
        state: run.state.as_str(),
        failure_reason: run.failure_reason.as_deref(),
    };
    let data = serde_json::to_string(&body).expect("a state serializes");
    Event::default().event("state").data(data)
}

fn read_failed(run_id: &str, what: &'static str, e: &dyn std::fmt::Display) -> Response {
    tracing::error!(%run_id, error = %e, "{what}");
    problem(StatusCode::INTERNAL_SERVER_ERROR, READ_FAILED_DETAIL)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::RunState;

    fn headers(value: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert("last-event-id", value.parse().expect("header value"));
        headers
    }

    #[test]
    fn last_event_id_is_a_seq_or_zero() {
        assert_eq!(last_event_id(&HeaderMap::new()), 0);
        assert_eq!(last_event_id(&headers("7")), 7);
        assert_eq!(last_event_id(&headers(" 7 ")), 7);
        assert_eq!(last_event_id(&headers("-3")), 0);
        assert_eq!(last_event_id(&headers("abc")), 0);
        assert_eq!(last_event_id(&headers("99999999999999999999")), i64::MAX);
        assert_eq!(last_event_id(&headers("-99999999999999999999")), 0);
    }

    proptest::proptest! {
        #[test]
        fn last_event_id_resumes_after_any_whole_number(
            seq in 0..=i64::MAX,
            lead in "[ \t]{0,3}",
            trail in "[ \t]{0,3}",
        ) {
            proptest::prop_assert_eq!(last_event_id(&headers(&format!("{lead}{seq}{trail}"))), seq);
        }

        #[test]
        fn last_event_id_replays_from_the_start_for_a_negative_number(seq in i64::MIN..0) {
            proptest::prop_assert_eq!(last_event_id(&headers(&seq.to_string())), 0);
        }

        #[test]
        fn last_event_id_is_never_negative(value in "[ -~]{0,40}") {
            proptest::prop_assert!(last_event_id(&headers(&value)) >= 0);
        }
    }

    #[test]
    fn state_data_leaves_out_an_absent_reason() {
        let completed = StateBody {
            state: RunState::Completed.as_str(),
            failure_reason: None,
        };
        assert_eq!(
            serde_json::to_value(completed).expect("serialize"),
            serde_json::json!({ "state": "completed" })
        );
        let failed = StateBody {
            state: RunState::Failed.as_str(),
            failure_reason: Some("Renew it."),
        };
        assert_eq!(
            serde_json::to_value(failed).expect("serialize"),
            serde_json::json!({ "state": "failed", "failureReason": "Renew it." })
        );
    }
}
