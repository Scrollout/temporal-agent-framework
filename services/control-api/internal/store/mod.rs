//! Run store: runs and output chunks in the `control_api` database (T050).
//!
//! Source: specs/001-tracer-bullet/data-model.md ("Run", "OutputChunk", "Data ownership and
//! access control"); research.md R8 (queries in `queries/**/*.sql`, loaded with
//! `sqlx::query_file!`).
//!
//! Every operation runs in one transaction that first sets `app.owner_id`
//! (`queries/session/set_owner.sql`, transaction-local). Row-level security then limits each
//! query to that owner: a run of another owner looks the same as an unknown run.
//! The pool connects as `control_api_runtime` (research R10 "Logins").
//!
//! Live fan-out (research R5): a write that stores chunks or a final state sends a `NOTIFY` on
//! the run's channel ([`run_channel`]) in the same transaction. [`RunStore::listen`] subscribes
//! to that channel on one `LISTEN` connection shared by all streams (`listener.rs`, T180). The
//! notification carries no data.

use std::fmt;

use sqlx::{PgPool, Postgres, Transaction};

mod listener;

use listener::{ListenHub, Subscription};

/// State of a run (data-model.md Run.state, FR-006).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RunState {
    Running,
    Completed,
    Stopped,
    Failed,
}

impl RunState {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Running => "running",
            Self::Completed => "completed",
            Self::Stopped => "stopped",
            Self::Failed => "failed",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "running" => Some(Self::Running),
            "completed" => Some(Self::Completed),
            "stopped" => Some(Self::Stopped),
            "failed" => Some(Self::Failed),
            _ => None,
        }
    }

    pub fn is_final(self) -> bool {
        self != Self::Running
    }
}

impl fmt::Display for RunState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// A final state (data-model.md "State transitions"). `Failed` carries the readable reason.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FinalState {
    Completed,
    Stopped,
    Failed { reason: Option<String> },
}

impl FinalState {
    pub fn state(&self) -> RunState {
        match self {
            Self::Completed => RunState::Completed,
            Self::Stopped => RunState::Stopped,
            Self::Failed { .. } => RunState::Failed,
        }
    }

    fn reason(&self) -> Option<&str> {
        match self {
            Self::Failed { reason } => reason.as_deref(),
            _ => None,
        }
    }
}

/// A stored run. Timestamps are UTC ISO 8601 text, as the API sends them.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredRun {
    pub id: String,
    pub owner_id: String,
    pub prompt: String,
    pub state: RunState,
    pub failure_reason: Option<String>,
    pub created_at: String,
    pub ended_at: Option<String>,
    pub last_seq: i32,
}

/// A stored output chunk (data-model.md OutputChunk).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StoredChunk {
    pub seq: i32,
    pub text: String,
}

/// One run of a list (`RunSummary` in the API).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListedRun {
    pub id: String,
    pub state: RunState,
    pub created_at: String,
}

/// One page of runs, newest first. `next_cursor` is set only if older runs follow: the id of
/// the last run of the page.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunList {
    pub runs: Vec<ListedRun>,
    pub next_cursor: Option<String>,
}

/// A running run older than the reconcile age (T121): what restarting its workflow needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StaleRun {
    pub id: String,
    pub prompt: String,
}

/// Result of [`RunStore::start`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StartOutcome {
    Started(StoredRun),
    /// The owner already has the configured maximum of running runs (FR-007b). Nothing stored.
    LimitReached,
}

/// Result of [`RunStore::append_chunks`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppendOutcome {
    /// The run is running. `inserted` counts new chunks; replayed seqs are not counted.
    Appended { inserted: i64 },
    /// The run reached a final state (FR-005). Nothing stored.
    Ended,
    /// Unknown run, or a run of another owner. Nothing stored.
    NotFound,
}

/// Result of [`RunStore::set_final_state`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FinalOutcome {
    /// The run was running and now has the final state.
    Changed(StoredRun),
    /// The run had already ended. Nothing changed: final states never change.
    Unchanged(StoredRun),
    /// Unknown run, or a run of another owner.
    NotFound,
}

/// Errors of the store.
#[derive(Debug)]
pub enum StoreError {
    /// A chunk `seq` is below 1 or above the `integer` range (data-model.md OutputChunk.seq).
    InvalidSeq(i64),
    /// The database returned a state value that is not a [`RunState`].
    UnknownState(String),
    /// The shared run listener has stopped (e.g. the pool is closed).
    ListenerClosed,
    Database(sqlx::Error),
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::InvalidSeq(seq) => write!(f, "chunk seq {seq} is out of range"),
            Self::UnknownState(state) => write!(f, "stored run state {state:?} is not known"),
            Self::ListenerClosed => f.write_str("the shared run listener has stopped"),
            Self::Database(e) => write!(f, "database error: {e}"),
        }
    }
}

impl std::error::Error for StoreError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Database(e) => Some(e),
            _ => None,
        }
    }
}

impl From<sqlx::Error> for StoreError {
    fn from(e: sqlx::Error) -> Self {
        Self::Database(e)
    }
}

pub type StoreResult<T> = Result<T, StoreError>;

/// True if `id` has the canonical UUID text form (8-4-4-4-12 hex digits). The store treats
/// any other id as unknown, so a malformed path id never reaches SQL as a cast error.
pub fn is_uuid(id: &str) -> bool {
    id.len() == 36
        && id.char_indices().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => c == '-',
            _ => c.is_ascii_hexdigit(),
        })
}

/// The `LISTEN`/`NOTIFY` channel of one run: `run_` and the 32 lowercase hex digits of the id.
/// The caller checks the id with [`is_uuid`] first. Upper and lower case ids give one channel.
pub fn run_channel(id: &str) -> String {
    let hex: String = id
        .chars()
        .filter(|c| *c != '-')
        .map(|c| c.to_ascii_lowercase())
        .collect();
    format!("run_{hex}")
}

/// Wakes on each change of one run (new chunks, final state). Shares one database connection
/// with all other listeners of the store; dropping the last listener of a run ends its `LISTEN`.
pub struct RunListener {
    subscription: Subscription,
}

impl RunListener {
    /// Waits for the next change. A lost connection also returns: the listener reconnects, and
    /// a notification sent while it was away is lost, so the caller reads the run again either
    /// way.
    pub async fn changed(&mut self) -> StoreResult<()> {
        self.subscription.changed().await
    }
}

/// Access to runs and chunks. Cheap to clone (the pool and the shared listener are shared).
#[derive(Clone)]
pub struct RunStore {
    pool: PgPool,
    hub: ListenHub,
}

impl RunStore {
    /// `pool` connects as `control_api_runtime`. The shared listener takes one connection of it
    /// while any run is listened to.
    pub fn new(pool: PgPool) -> Self {
        Self {
            hub: ListenHub::new(pool.clone()),
            pool,
        }
    }

    /// Begins a transaction scoped to `owner_id` for row-level security.
    async fn begin(&self, owner_id: &str) -> StoreResult<Transaction<'static, Postgres>> {
        let mut tx = self.pool.begin().await?;
        sqlx::query_file!("queries/session/set_owner.sql", owner_id)
            .fetch_one(&mut *tx)
            .await?;
        Ok(tx)
    }

    /// Creates a run in state `running` if the owner has fewer than `max_running` running runs
    /// (FR-001, FR-007b). Starts of one owner are serialized, so concurrent starts cannot pass
    /// the maximum. The caller validates the prompt and makes the UUID v7 `id`.
    pub async fn start(
        &self,
        owner_id: &str,
        id: &str,
        prompt: &str,
        max_running: u32,
    ) -> StoreResult<StartOutcome> {
        let mut tx = self.begin(owner_id).await?;
        sqlx::query_file!("queries/runs/lock_starts.sql", owner_id)
            .fetch_one(&mut *tx)
            .await?;
        let running = sqlx::query_file!("queries/runs/count_running.sql")
            .fetch_one(&mut *tx)
            .await?
            .running;
        if running >= i64::from(max_running) {
            tx.rollback().await?;
            return Ok(StartOutcome::LimitReached);
        }
        let row = sqlx::query_file!("queries/runs/insert.sql", id, owner_id, prompt)
            .fetch_one(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(StartOutcome::Started(StoredRun {
            id: row.id,
            owner_id: owner_id.to_owned(),
            prompt: row.prompt,
            state: parse_state(&row.state)?,
            failure_reason: None,
            created_at: row.created_at,
            ended_at: None,
            last_seq: 0,
        }))
    }

    /// Reads one run. `None` if unknown or of another owner.
    pub async fn get(&self, owner_id: &str, id: &str) -> StoreResult<Option<StoredRun>> {
        if !is_uuid(id) {
            return Ok(None);
        }
        let mut tx = self.begin(owner_id).await?;
        let run = get_in(&mut tx, owner_id, id).await?;
        tx.commit().await?;
        Ok(run)
    }

    /// Up to `limit` runs of the owner, newest first by id (FR-007a), older than the run
    /// `cursor` if given. The caller checks `cursor` with [`is_uuid`] and `limit >= 1`.
    pub async fn list_newest(
        &self,
        owner_id: &str,
        cursor: Option<&str>,
        limit: u32,
    ) -> StoreResult<RunList> {
        let page_size = usize::try_from(limit).unwrap_or(usize::MAX);
        // One row more than the page tells if older runs follow.
        let mut tx = self.begin(owner_id).await?;
        let rows = sqlx::query_file!(
            "queries/runs/list_newest.sql",
            owner_id,
            cursor,
            i64::from(limit) + 1,
        )
        .fetch_all(&mut *tx)
        .await?;
        tx.commit().await?;
        let more = rows.len() > page_size;
        let runs = rows
            .into_iter()
            .take(page_size)
            .map(|r| {
                Ok(ListedRun {
                    id: r.id,
                    state: parse_state(&r.state)?,
                    created_at: r.created_at,
                })
            })
            .collect::<StoreResult<Vec<_>>>()?;
        let next_cursor = if more {
            runs.last().map(|r| r.id.clone())
        } else {
            None
        };
        Ok(RunList { runs, next_cursor })
    }

    /// Listens for changes of one run (research R5). Open it before the first read, so no
    /// change between the read and the wait is missed. `None` if `id` is not a UUID.
    pub async fn listen(&self, id: &str) -> StoreResult<Option<RunListener>> {
        if !is_uuid(id) {
            return Ok(None);
        }
        let subscription = self.hub.subscribe(run_channel(id)).await?;
        Ok(Some(RunListener { subscription }))
    }

    /// Running runs of the owner created more than `min_age` ago, oldest first (T121).
    pub async fn stale_running(
        &self,
        owner_id: &str,
        min_age: std::time::Duration,
    ) -> StoreResult<Vec<StaleRun>> {
        let mut tx = self.begin(owner_id).await?;
        let rows = sqlx::query_file!("queries/runs/list_stale_running.sql", min_age.as_secs_f64())
            .fetch_all(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(rows
            .into_iter()
            .map(|r| StaleRun {
                id: r.id,
                prompt: r.prompt,
            })
            .collect())
    }

    /// Number of running runs of the owner (FR-007b).
    pub async fn count_running(&self, owner_id: &str) -> StoreResult<i64> {
        let mut tx = self.begin(owner_id).await?;
        let running = sqlx::query_file!("queries/runs/count_running.sql")
            .fetch_one(&mut *tx)
            .await?
            .running;
        tx.commit().await?;
        Ok(running)
    }

    /// Appends chunks to a running run (FR-003, FR-005). Idempotent: a seq stored before is
    /// ignored, and a seq twice in `chunks` keeps the first text. `Run.last_seq` becomes the
    /// highest stored seq. If any seq is out of range: nothing is stored.
    pub async fn append_chunks(
        &self,
        owner_id: &str,
        id: &str,
        chunks: &[(i64, String)],
    ) -> StoreResult<AppendOutcome> {
        let mut seqs = Vec::with_capacity(chunks.len());
        let mut texts = Vec::with_capacity(chunks.len());
        for (seq, text) in chunks {
            let valid = i32::try_from(*seq).ok().filter(|s| *s >= 1);
            seqs.push(valid.ok_or(StoreError::InvalidSeq(*seq))?);
            texts.push(text.clone());
        }
        if !is_uuid(id) {
            return Ok(AppendOutcome::NotFound);
        }
        let mut tx = self.begin(owner_id).await?;
        let row = sqlx::query_file!("queries/chunks/append.sql", id, &seqs, &texts)
            .fetch_one(&mut *tx)
            .await?;
        if row.inserted > 0 {
            notify(&mut tx, id).await?;
        }
        let outcome = if row.running {
            AppendOutcome::Appended {
                inserted: row.inserted,
            }
        } else if get_in(&mut tx, owner_id, id).await?.is_some() {
            AppendOutcome::Ended
        } else {
            AppendOutcome::NotFound
        };
        tx.commit().await?;
        Ok(outcome)
    }

    /// Stored chunks with `seq > after_seq`, in seq order (FR-007). Empty for an unknown run or
    /// a run of another owner.
    pub async fn chunks_after(
        &self,
        owner_id: &str,
        id: &str,
        after_seq: i64,
    ) -> StoreResult<Vec<StoredChunk>> {
        if !is_uuid(id) {
            return Ok(Vec::new());
        }
        // Clamp to the column range: below 0 means "from the start", above means "nothing".
        let after = i32::try_from(after_seq.max(0)).unwrap_or(i32::MAX);
        let mut tx = self.begin(owner_id).await?;
        let rows = sqlx::query_file!("queries/chunks/read_after.sql", id, after)
            .fetch_all(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(rows
            .into_iter()
            .map(|r| StoredChunk {
                seq: r.seq,
                text: r.text,
            })
            .collect())
    }

    /// Moves a running run to `final_state` once (FR-005, FR-006). Sets `ended_at`; stores the
    /// reason only with `failed`. A run that already ended stays unchanged.
    pub async fn set_final_state(
        &self,
        owner_id: &str,
        id: &str,
        final_state: &FinalState,
    ) -> StoreResult<FinalOutcome> {
        if !is_uuid(id) {
            return Ok(FinalOutcome::NotFound);
        }
        let mut tx = self.begin(owner_id).await?;
        let changed = sqlx::query_file!(
            "queries/runs/set_final_state.sql",
            id,
            final_state.state().as_str(),
            final_state.reason(),
        )
        .fetch_optional(&mut *tx)
        .await?
        .is_some();
        if changed {
            notify(&mut tx, id).await?;
        }
        let run = get_in(&mut tx, owner_id, id).await?;
        tx.commit().await?;
        Ok(match run {
            None => FinalOutcome::NotFound,
            Some(run) if changed => FinalOutcome::Changed(run),
            Some(run) => FinalOutcome::Unchanged(run),
        })
    }
}

fn parse_state(value: &str) -> StoreResult<RunState> {
    RunState::parse(value).ok_or_else(|| StoreError::UnknownState(value.to_owned()))
}

/// Wakes the listeners of run `id` when `tx` commits.
async fn notify(tx: &mut Transaction<'static, Postgres>, id: &str) -> StoreResult<()> {
    sqlx::query_file!("queries/runs/notify.sql", run_channel(id))
        .fetch_one(&mut **tx)
        .await?;
    Ok(())
}

/// Reads one run inside an owner-scoped transaction.
async fn get_in(
    tx: &mut Transaction<'static, Postgres>,
    owner_id: &str,
    id: &str,
) -> StoreResult<Option<StoredRun>> {
    let Some(row) = sqlx::query_file!("queries/runs/get.sql", id)
        .fetch_optional(&mut **tx)
        .await?
    else {
        return Ok(None);
    };
    Ok(Some(StoredRun {
        id: row.id,
        owner_id: owner_id.to_owned(),
        prompt: row.prompt,
        state: parse_state(&row.state)?,
        failure_reason: row.failure_reason,
        created_at: row.created_at,
        ended_at: row.ended_at,
        last_seq: row.last_seq,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuid_form() {
        assert!(is_uuid("0193a5b2-7c00-7000-8000-000000000001"));
        assert!(is_uuid("0193A5B2-7C00-7000-8000-00000000000F"));
        for bad in [
            "",
            "not-a-uuid",
            "0193a5b2-7c00-7000-8000-00000000000",
            "0193a5b2-7c00-7000-8000-0000000000001",
            "0193a5b2x7c00-7000-8000-000000000001",
            "0193a5b2-7c00-7000-8000-00000000000g",
            "0193a5b27c0070008000000000000001",
        ] {
            assert!(!is_uuid(bad), "{bad:?}");
        }
    }

    #[test]
    fn channel_is_one_per_run_and_case_free() {
        let lower = run_channel("0193a5b2-7c00-7000-8000-00000000000f");
        assert_eq!(lower, "run_0193a5b27c007000800000000000000f");
        assert_eq!(run_channel("0193A5B2-7C00-7000-8000-00000000000F"), lower);
        assert!(lower.len() <= 63, "PostgreSQL identifier limit");
    }

    #[test]
    fn state_round_trip() {
        for state in [
            RunState::Running,
            RunState::Completed,
            RunState::Stopped,
            RunState::Failed,
        ] {
            assert_eq!(RunState::parse(state.as_str()), Some(state));
            assert_eq!(state.is_final(), state != RunState::Running);
        }
        assert_eq!(RunState::parse("Running"), None);
    }

    #[test]
    fn reason_only_with_failed() {
        let failed = FinalState::Failed {
            reason: Some("Renew it.".into()),
        };
        assert_eq!(failed.reason(), Some("Renew it."));
        assert_eq!(failed.state(), RunState::Failed);
        assert_eq!(FinalState::Completed.reason(), None);
        assert_eq!(FinalState::Stopped.state(), RunState::Stopped);
    }
}
