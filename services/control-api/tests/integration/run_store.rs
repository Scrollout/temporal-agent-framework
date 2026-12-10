//! Integration tests for the run store (T050, `control_api::store`).
//!
//! Source: specs/001-tracer-bullet/data-model.md ("Run", "OutputChunk", "Data ownership and
//! access control"); spec.md FR-003, FR-005, FR-006, FR-007, FR-007b.
//!
//! Setup per test: a throwaway database on the server named by `CONTROL_API_TEST_DATABASE_URL`
//! (superuser URL; no default), the migrations from `migrations/`, and a pool that connects as
//! `control_api_runtime` (the role the service uses).
//!
//! SQL rule (constitution VIII): the only SQL here is the shared create and drop files of the
//! access tests; the store loads its own queries with `query_file!`.

use std::collections::HashSet;
use std::path::Path;
use std::str::FromStr;
use std::sync::OnceLock;
use std::time::Duration;

use control_api::store::{
    AppendOutcome, FinalOutcome, FinalState, RunState, RunStore, StartOutcome, StoreError,
    StoredChunk,
};
use sqlx::migrate::Migrator;
use sqlx::postgres::{PgConnectOptions, PgPoolOptions};
use sqlx::{Connection, PgConnection};
use tokio::sync::Mutex;

const CREATE_DATABASE: &str = include_str!("sql/create_database.sql");
const DROP_DATABASE: &str = include_str!("sql/drop_database.sql");

const OWNER: &str = "owner-a";
const OTHER_OWNER: &str = "owner-b";

static SETUP_LOCK: Mutex<()> = Mutex::const_new(());
static ADMIN_OPTIONS: OnceLock<PgConnectOptions> = OnceLock::new();

fn admin_options() -> PgConnectOptions {
    ADMIN_OPTIONS
        .get_or_init(|| {
            let url = std::env::var("CONTROL_API_TEST_DATABASE_URL").expect(
                "CONTROL_API_TEST_DATABASE_URL is not set. Set it to a superuser URL of a \
                 PostgreSQL 16 server, e.g. postgres://user:pass@host:port/postgres",
            );
            PgConnectOptions::from_str(&url).expect("CONTROL_API_TEST_DATABASE_URL is not valid")
        })
        .clone()
}

/// Runs one statement of a reviewed `.sql` file (database name filled in, hex only).
async fn run_admin_sql(conn: &mut PgConnection, template: &str, name: &str) {
    // The name is hex made by the test; a static str is required, so leak it.
    let sql: &'static str = Box::leak(template.replace("{db}", name).into_boxed_str());
    sqlx::query(sql) // sql-check: allow runs text of a reviewed .sql file via include_str!
        .execute(&mut *conn)
        .await
        .expect("admin statement failed");
}

struct Env {
    name: String,
    store: RunStore,
    pool: sqlx::PgPool,
}

impl Env {
    async fn new() -> Self {
        let name = format!("control_api_test_{}", uuid::Uuid::now_v7().simple());
        let admin = admin_options();
        let _guard = SETUP_LOCK.lock().await;
        let mut conn = PgConnection::connect_with(&admin)
            .await
            .expect("cannot connect as admin");
        run_admin_sql(&mut conn, CREATE_DATABASE, &name).await;
        conn.close().await.expect("close failed");

        let options = admin.database(&name);
        let mut migrated = PgConnection::connect_with(&options)
            .await
            .expect("cannot connect");
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("migrations");
        Migrator::new(dir.as_path())
            .await
            .expect("cannot read migrations")
            .run(&mut migrated)
            .await
            .expect("migrations failed");
        migrated.close().await.expect("close failed");

        let pool = PgPoolOptions::new()
            .max_connections(8)
            .connect_with(options.options([("role", "control_api_runtime")]))
            .await
            .expect("cannot connect as control_api_runtime");
        Self {
            name,
            store: RunStore::new(pool.clone()),
            pool,
        }
    }

    async fn finish(self) {
        self.pool.close().await;
        let mut conn = PgConnection::connect_with(&admin_options())
            .await
            .expect("connect");
        run_admin_sql(&mut conn, DROP_DATABASE, &self.name).await;
        conn.close().await.expect("close failed");
    }

    async fn start(&self, owner: &str) -> String {
        let id = new_id();
        match self
            .store
            .start(owner, &id, "prompt", 100)
            .await
            .expect("start")
        {
            StartOutcome::Started(run) => run.id,
            StartOutcome::LimitReached => panic!("limit reached"),
        }
    }

    async fn state(&self, id: &str) -> RunState {
        self.store
            .get(OWNER, id)
            .await
            .expect("get")
            .expect("run exists")
            .state
    }
}

fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

fn chunks(items: &[(i64, &str)]) -> Vec<(i64, String)> {
    items.iter().map(|(s, t)| (*s, (*t).to_owned())).collect()
}

fn stored(items: &[(i32, &str)]) -> Vec<StoredChunk> {
    items
        .iter()
        .map(|(seq, text)| StoredChunk {
            seq: *seq,
            text: (*text).to_owned(),
        })
        .collect()
}

#[tokio::test]
async fn start_creates_a_running_run_visible_only_to_its_owner() {
    let env = Env::new().await;
    let id = new_id();
    let outcome = env.store.start(OWNER, &id, "say hello", 2).await.unwrap();
    let StartOutcome::Started(run) = outcome else {
        panic!("not started: {outcome:?}");
    };
    assert_eq!(run.id, id);
    assert_eq!(run.owner_id, OWNER);
    assert_eq!(run.prompt, "say hello");
    assert_eq!(run.state, RunState::Running);
    assert_eq!(run.ended_at, None);
    assert_eq!(run.last_seq, 0);
    assert!(run.created_at.ends_with('Z'), "{}", run.created_at);

    assert_eq!(env.store.get(OWNER, &id).await.unwrap(), Some(run));
    assert_eq!(env.store.get(OTHER_OWNER, &id).await.unwrap(), None);
    assert_eq!(env.store.get(OWNER, &new_id()).await.unwrap(), None);
    assert_eq!(env.store.get(OWNER, "not-a-uuid").await.unwrap(), None);
    assert_eq!(env.store.count_running(OWNER).await.unwrap(), 1);
    assert_eq!(env.store.count_running(OTHER_OWNER).await.unwrap(), 0);
    env.finish().await;
}

#[tokio::test]
async fn start_at_the_maximum_is_refused_and_an_ended_run_frees_a_place() {
    let env = Env::new().await;
    let first = new_id();
    for id in [&first, &new_id()] {
        let outcome = env.store.start(OWNER, id, "p", 2).await.unwrap();
        assert!(matches!(outcome, StartOutcome::Started(_)), "{outcome:?}");
    }
    let refused = env.store.start(OWNER, &new_id(), "p", 2).await.unwrap();
    assert_eq!(refused, StartOutcome::LimitReached);
    assert_eq!(env.store.count_running(OWNER).await.unwrap(), 2);

    // The maximum counts running runs of the owner only.
    let other = env
        .store
        .start(OTHER_OWNER, &new_id(), "p", 2)
        .await
        .unwrap();
    assert!(matches!(other, StartOutcome::Started(_)), "{other:?}");

    env.store
        .set_final_state(OWNER, &first, &FinalState::Completed)
        .await
        .unwrap();
    let again = env.store.start(OWNER, &new_id(), "p", 2).await.unwrap();
    assert!(matches!(again, StartOutcome::Started(_)), "{again:?}");
    env.finish().await;
}

#[tokio::test]
async fn concurrent_starts_do_not_pass_the_maximum() {
    let env = Env::new().await;
    let mut tasks = Vec::new();
    for _ in 0..8 {
        let store = env.store.clone();
        tasks.push(tokio::spawn(async move {
            store.start(OWNER, &new_id(), "p", 3).await.unwrap()
        }));
    }
    let mut started = 0;
    for task in tasks {
        if matches!(task.await.unwrap(), StartOutcome::Started(_)) {
            started += 1;
        }
    }
    assert_eq!(started, 3);
    assert_eq!(env.store.count_running(OWNER).await.unwrap(), 3);
    env.finish().await;
}

#[tokio::test]
async fn append_is_idempotent_and_last_seq_never_goes_down() {
    let env = Env::new().await;
    let id = env.start(OWNER).await;
    let append =
        async |items: &[(i64, &str)]| env.store.append_chunks(OWNER, &id, &chunks(items)).await;

    assert_eq!(
        append(&[(1, "one"), (2, "two"), (2, "TWO")]).await.unwrap(),
        AppendOutcome::Appended { inserted: 2 },
        "a seq twice in one batch keeps the first"
    );
    assert_eq!(
        append(&[(1, "x"), (2, "y"), (3, "three")]).await.unwrap(),
        AppendOutcome::Appended { inserted: 1 },
        "stored seqs are ignored"
    );
    assert_eq!(
        append(&[(5, "five")]).await.unwrap(),
        AppendOutcome::Appended { inserted: 1 }
    );
    assert_eq!(
        append(&[(4, "four")]).await.unwrap(),
        AppendOutcome::Appended { inserted: 1 }
    );
    assert_eq!(
        append(&[]).await.unwrap(),
        AppendOutcome::Appended { inserted: 0 }
    );

    let run = env.store.get(OWNER, &id).await.unwrap().unwrap();
    assert_eq!(
        run.last_seq, 5,
        "highest stored seq; a late lower seq does not lower it"
    );
    assert_eq!(
        env.store.chunks_after(OWNER, &id, 0).await.unwrap(),
        stored(&[
            (1, "one"),
            (2, "two"),
            (3, "three"),
            (4, "four"),
            (5, "five")
        ])
    );
    assert_eq!(
        env.store.chunks_after(OWNER, &id, 3).await.unwrap(),
        stored(&[(4, "four"), (5, "five")])
    );
    assert_eq!(
        env.store.chunks_after(OWNER, &id, -7).await.unwrap().len(),
        5,
        "below 0 reads from the start"
    );
    assert!(
        env.store
            .chunks_after(OWNER, &id, 5)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        env.store
            .chunks_after(OWNER, &id, i64::MAX)
            .await
            .unwrap()
            .is_empty()
    );
    assert!(
        env.store
            .chunks_after(OTHER_OWNER, &id, 0)
            .await
            .unwrap()
            .is_empty()
    );
    env.finish().await;
}

#[tokio::test]
async fn an_out_of_range_seq_stores_nothing() {
    let env = Env::new().await;
    let id = env.start(OWNER).await;
    for bad in [0, -1, i64::from(i32::MAX) + 1] {
        let err = env
            .store
            .append_chunks(OWNER, &id, &chunks(&[(1, "one"), (bad, "bad")]))
            .await
            .unwrap_err();
        assert!(
            matches!(err, StoreError::InvalidSeq(s) if s == bad),
            "{err}"
        );
    }
    assert!(
        env.store
            .chunks_after(OWNER, &id, 0)
            .await
            .unwrap()
            .is_empty()
    );
    assert_eq!(
        env.store.get(OWNER, &id).await.unwrap().unwrap().last_seq,
        0
    );
    env.finish().await;
}

#[tokio::test]
async fn append_tells_ended_from_unknown_and_foreign() {
    let env = Env::new().await;
    let id = env.start(OWNER).await;
    env.store
        .append_chunks(OWNER, &id, &chunks(&[(1, "one")]))
        .await
        .unwrap();
    let foreign = env
        .store
        .append_chunks(OTHER_OWNER, &id, &chunks(&[(2, "evil")]))
        .await
        .unwrap();
    assert_eq!(foreign, AppendOutcome::NotFound);
    for unknown in [new_id(), "not-a-uuid".to_owned()] {
        let outcome = env
            .store
            .append_chunks(OWNER, &unknown, &chunks(&[(1, "x")]))
            .await
            .unwrap();
        assert_eq!(outcome, AppendOutcome::NotFound, "{unknown}");
    }

    env.store
        .set_final_state(OWNER, &id, &FinalState::Stopped)
        .await
        .unwrap();
    for items in [&[(2, "late")][..], &[(1, "one")][..]] {
        let outcome = env
            .store
            .append_chunks(OWNER, &id, &chunks(items))
            .await
            .unwrap();
        assert_eq!(outcome, AppendOutcome::Ended);
    }
    assert_eq!(
        env.store.chunks_after(OWNER, &id, 0).await.unwrap(),
        stored(&[(1, "one")])
    );
    assert_eq!(
        env.store.get(OWNER, &id).await.unwrap().unwrap().last_seq,
        1
    );
    env.finish().await;
}

#[tokio::test]
async fn a_final_state_is_written_once() {
    let env = Env::new().await;
    let id = env.start(OWNER).await;
    let failed = FinalState::Failed {
        reason: Some("The credential is not valid. Renew it.".into()),
    };
    let FinalOutcome::Changed(first) = env
        .store
        .set_final_state(OWNER, &id, &failed)
        .await
        .unwrap()
    else {
        panic!("not changed");
    };
    assert_eq!(first.state, RunState::Failed);
    assert_eq!(
        first.failure_reason.as_deref(),
        Some("The credential is not valid. Renew it.")
    );
    assert!(first.ended_at.as_deref().is_some_and(|t| t.ends_with('Z')));

    for later in [
        FinalState::Completed,
        FinalState::Stopped,
        FinalState::Failed {
            reason: Some("other".into()),
        },
    ] {
        let outcome = env.store.set_final_state(OWNER, &id, &later).await.unwrap();
        assert_eq!(outcome, FinalOutcome::Unchanged(first.clone()), "{later:?}");
    }
    assert_eq!(env.state(&id).await, RunState::Failed);
    env.finish().await;
}

#[tokio::test]
async fn the_reason_is_stored_only_with_failed() {
    let env = Env::new().await;
    for final_state in [FinalState::Completed, FinalState::Stopped] {
        let id = env.start(OWNER).await;
        let FinalOutcome::Changed(run) = env
            .store
            .set_final_state(OWNER, &id, &final_state)
            .await
            .unwrap()
        else {
            panic!("not changed");
        };
        assert_eq!(run.state, final_state.state());
        assert_eq!(run.failure_reason, None);
        assert!(run.ended_at.is_some());
    }
    let id = env.start(OWNER).await;
    let outcome = env
        .store
        .set_final_state(OWNER, &id, &FinalState::Failed { reason: None })
        .await
        .unwrap();
    assert!(
        matches!(&outcome, FinalOutcome::Changed(run) if run.failure_reason.is_none()),
        "{outcome:?}"
    );
    env.finish().await;
}

#[tokio::test]
async fn set_final_state_on_unknown_or_foreign_runs_changes_nothing() {
    let env = Env::new().await;
    let id = env.start(OWNER).await;
    for (owner, run_id) in [
        (OTHER_OWNER, id.clone()),
        (OWNER, new_id()),
        (OWNER, "not-a-uuid".to_owned()),
    ] {
        let outcome = env
            .store
            .set_final_state(owner, &run_id, &FinalState::Completed)
            .await
            .unwrap();
        assert_eq!(outcome, FinalOutcome::NotFound, "{owner} {run_id}");
    }
    assert_eq!(env.state(&id).await, RunState::Running);
    env.finish().await;
}

#[tokio::test]
async fn ids_are_unique_per_run() {
    let env = Env::new().await;
    let mut ids = HashSet::new();
    for _ in 0..3 {
        assert!(ids.insert(env.start(OWNER).await));
    }
    let id = ids.iter().next().unwrap().clone();
    let err = env.store.start(OWNER, &id, "p", 100).await.unwrap_err();
    assert!(
        matches!(&err, StoreError::Database(sqlx::Error::Database(e)) if e.is_unique_violation()),
        "{err}"
    );
    env.finish().await;
}

/// Waits for one change of the run, or fails after `timeout`.
async fn changed_within(listener: &mut control_api::store::RunListener, timeout: Duration) -> bool {
    tokio::time::timeout(timeout, listener.changed())
        .await
        .map(|r| r.expect("listener"))
        .is_ok()
}

#[tokio::test]
async fn stored_chunks_and_a_final_state_wake_the_run_listener() {
    let env = Env::new().await;
    let id = env.start(OWNER).await;
    let other = env.start(OWNER).await;
    let mut listener = env.store.listen(&id).await.unwrap().expect("listener");
    let wait = Duration::from_secs(10);
    let quiet = Duration::from_millis(300);

    env.store
        .append_chunks(OWNER, &id, &chunks(&[(1, "a")]))
        .await
        .unwrap();
    assert!(changed_within(&mut listener, wait).await, "new chunk");

    // Changes of another run, and writes that change nothing, do not wake it.
    env.store
        .append_chunks(OWNER, &other, &chunks(&[(1, "b")]))
        .await
        .unwrap();
    env.store
        .append_chunks(OWNER, &id, &chunks(&[(1, "a")]))
        .await
        .unwrap();
    assert!(!changed_within(&mut listener, quiet).await, "no change");

    env.store
        .set_final_state(OWNER, &id, &FinalState::Completed)
        .await
        .unwrap();
    assert!(changed_within(&mut listener, wait).await, "final state");
    env.store
        .set_final_state(OWNER, &id, &FinalState::Stopped)
        .await
        .unwrap();
    assert!(
        !changed_within(&mut listener, quiet).await,
        "final states never change"
    );

    assert!(env.store.listen("not-a-uuid").await.unwrap().is_none());
    drop(listener);
    env.finish().await;
}
