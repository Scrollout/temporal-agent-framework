//! Contract test for CORS on the public API (T103; US1/AC1, FR-015, FR-017).
//!
//! No database needed: the pool is lazy and points at a closed port. Responses of the data
//! handlers may be errors; the tests check only CORS headers and the ingest auth status.

use std::sync::Arc;
use std::time::Duration;

use control_api::{
    ControlApiConfig, RunWorkflowInput, StartFuture, Started, StopFuture, Stopped, WorkflowStarter,
};
use sqlx::postgres::PgPoolOptions;
use tokio::net::TcpListener;

const ALLOWED: &str = "http://localhost:8081";

struct NoStarter;
impl WorkflowStarter for NoStarter {
    fn start_run(&self, _input: RunWorkflowInput) -> StartFuture<'_> {
        Box::pin(async { Ok(Started::New) })
    }
    fn stop_run(&self, _run_id: String) -> StopFuture<'_> {
        Box::pin(async { Ok(Stopped::Signaled) })
    }
    fn describe_run(&self, run_id: String) -> control_api::DescribeFuture<'_> {
        panic!("the CORS tests describe no workflow: {run_id}");
    }
}

/// Serves both routers (T190: each on its own port). Returns the public base URL; the ingest base
/// URL comes from [`serve_ingest`].
async fn serve(origins: Vec<String>) -> String {
    serve_both(origins).await.0
}

async fn serve_ingest(origins: Vec<String>) -> String {
    serve_both(origins).await.1
}

async fn serve_both(origins: Vec<String>) -> (String, String) {
    let pool = PgPoolOptions::new()
        .acquire_timeout(Duration::from_millis(200))
        .connect_lazy("postgres://u:p@127.0.0.1:1/d")
        .expect("lazy pool");
    let config = ControlApiConfig {
        owner_id: "o".into(),
        max_prompt_chars: 10,
        max_running_runs: 1,
        max_page_size: 50,
        ingest_token: "t".into(),
        cors_allowed_origins: origins,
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

fn acao(r: &reqwest::Response) -> Option<String> {
    r.headers()
        .get("access-control-allow-origin")
        .map(|v| v.to_str().expect("ascii").to_owned())
}

#[tokio::test]
async fn allowed_origin_gets_headers_on_requests_and_preflight() {
    let base = serve(vec![ALLOWED.into()]).await;
    let c = reqwest::Client::new();
    let r = c
        .get(format!("{base}/v1/runs/x"))
        .header("origin", ALLOWED)
        .send()
        .await
        .expect("get");
    assert_eq!(acao(&r).as_deref(), Some(ALLOWED));
    let r = c
        .request(reqwest::Method::OPTIONS, format!("{base}/v1/runs"))
        .header("origin", ALLOWED)
        .header("access-control-request-method", "POST")
        .header(
            "access-control-request-headers",
            "content-type,x-ms-useragent",
        )
        .send()
        .await
        .expect("preflight");
    assert_eq!(r.status(), 204);
    assert_eq!(acao(&r).as_deref(), Some(ALLOWED));
    let headers = r.headers()["access-control-allow-headers"]
        .to_str()
        .expect("ascii");
    assert!(headers.contains("x-ms-useragent"), "{headers}");
    let methods = r.headers()["access-control-allow-methods"]
        .to_str()
        .expect("ascii");
    assert!(methods.contains("POST"), "{methods}");
}

#[tokio::test]
async fn other_origin_gets_no_headers() {
    let base = serve(vec![ALLOWED.into()]).await;
    let c = reqwest::Client::new();
    let r = c
        .get(format!("{base}/v1/runs/x"))
        .header("origin", "http://evil.example")
        .send()
        .await
        .expect("get");
    assert_eq!(acao(&r), None);
    let r = c
        .request(reqwest::Method::OPTIONS, format!("{base}/v1/runs"))
        .header("origin", "http://evil.example")
        .header("access-control-request-method", "POST")
        .send()
        .await
        .expect("preflight");
    assert_eq!(acao(&r), None);
    assert_ne!(r.status(), 204);
}

#[tokio::test]
async fn empty_allow_list_sends_no_headers() {
    let base = serve(vec![]).await;
    let r = reqwest::Client::new()
        .get(format!("{base}/v1/runs/x"))
        .header("origin", ALLOWED)
        .send()
        .await
        .expect("get");
    assert_eq!(acao(&r), None);
}

#[tokio::test]
async fn ingest_api_never_gets_cors_headers() {
    let base = serve_ingest(vec![ALLOWED.into()]).await;
    let c = reqwest::Client::new();
    let r = c
        .post(format!("{base}/internal/v1/runs/x/state"))
        .header("origin", ALLOWED)
        .send()
        .await
        .expect("post");
    assert_eq!(r.status(), 401);
    assert_eq!(acao(&r), None);
    let r = c
        .request(
            reqwest::Method::OPTIONS,
            format!("{base}/internal/v1/runs/x/state"),
        )
        .header("origin", ALLOWED)
        .header("access-control-request-method", "POST")
        .send()
        .await
        .expect("preflight");
    assert_eq!(acao(&r), None);
}
