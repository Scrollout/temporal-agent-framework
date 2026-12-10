//! The ingest API has its own listener (T190; FR-017, Constitution IV).
//!
//! The public API (`/v1`) and the ingest API (`/internal/v1`) are two routers. The service
//! serves them on two ports. Only the public port has an edge (Traefik route, test NodePort), so
//! no edge reaches `/internal/v1`, whatever path it forwards.
//!
//! No database needed: the pool is lazy and points at a closed port. The tests check only the
//! routes of each listener.

use std::sync::Arc;
use std::time::Duration;

use control_api::{
    ControlApiConfig, RunWorkflowInput, StartFuture, Started, StopFuture, Stopped, WorkflowStarter,
};
use sqlx::postgres::PgPoolOptions;
use tokio::net::TcpListener;

const TOKEN: &str = "ingest-test-token";

struct NoStarter;
impl WorkflowStarter for NoStarter {
    fn start_run(&self, _input: RunWorkflowInput) -> StartFuture<'_> {
        Box::pin(async { Ok(Started::New) })
    }
    fn stop_run(&self, _run_id: String) -> StopFuture<'_> {
        Box::pin(async { Ok(Stopped::Signaled) })
    }
    fn describe_run(&self, run_id: String) -> control_api::DescribeFuture<'_> {
        panic!("these tests describe no workflow: {run_id}");
    }
}

/// Serves both routers on their own ports. Returns (public base URL, ingest base URL).
async fn serve() -> (String, String) {
    let pool = PgPoolOptions::new()
        .acquire_timeout(Duration::from_millis(200))
        .connect_lazy("postgres://u:p@127.0.0.1:1/d")
        .expect("lazy pool");
    let config = ControlApiConfig {
        owner_id: "o".into(),
        max_prompt_chars: 10,
        max_running_runs: 1,
        max_page_size: 50,
        ingest_token: TOKEN.into(),
        cors_allowed_origins: vec![],
    };
    let routers = control_api::routers(config, pool, Arc::new(NoStarter));
    let mut bases = Vec::new();
    for router in [routers.public, routers.ingest] {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");
        tokio::spawn(async move { axum::serve(listener, router).await.expect("serve") });
        bases.push(format!("http://{addr}"));
    }
    (bases.remove(0), bases.remove(0))
}

#[tokio::test]
async fn the_public_port_does_not_serve_the_ingest_api() {
    let (public, _) = serve().await;
    let c = reqwest::Client::new();
    for what in ["chunks", "state"] {
        // Even with the right credential: the route does not exist on this port.
        let r = c
            .post(format!("{public}/internal/v1/runs/x/{what}"))
            .bearer_auth(TOKEN)
            .header("X-Owner-Id", "o")
            .json(&serde_json::json!({}))
            .send()
            .await
            .expect("post");
        assert_eq!(r.status(), 404, "{what}");
    }
}

#[tokio::test]
async fn the_ingest_port_serves_only_the_ingest_api() {
    let (_, ingest) = serve().await;
    let c = reqwest::Client::new();
    // The ingest route exists: without the credential it answers 401, not 404.
    let r = c
        .post(format!("{ingest}/internal/v1/runs/x/state"))
        .send()
        .await
        .expect("post");
    assert_eq!(r.status(), 401);
    // No public route on the ingest port.
    for path in ["/v1/runs", "/v1/runs/x"] {
        let r = c.get(format!("{ingest}{path}")).send().await.expect("get");
        assert_eq!(r.status(), 404, "{path}");
    }
}
