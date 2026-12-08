//! T016: `init` installs the subscriber and survives an unreachable endpoint.
//! One test only: the global subscriber installs once per process.

use telemetry::{Config, InitError, init, run_span};

#[tokio::test]
async fn init_with_unreachable_endpoint_does_not_fail() {
    let cfg = Config {
        service_name: "test-service".into(),
        // Reserved TEST-NET address; nothing listens there.
        otlp_endpoint: "http://192.0.2.1:4318".into(),
        log_level: "info,hyper=warn".into(),
    };
    let guard = init(&cfg).expect("init must not fail on an unreachable endpoint");
    {
        let span = run_span("4f0c2d6e-8a1b-4c3d-9e5f-7a6b5c4d3e2f");
        let _g = span.enter();
        tracing::info!("run started");
    }
    assert!(matches!(init(&cfg), Err(InitError::AlreadyInitialized)));
    drop(guard);
}

#[test]
fn init_rejects_bad_log_level() {
    let cfg = Config {
        service_name: "x".into(),
        otlp_endpoint: "http://192.0.2.1:4318".into(),
        log_level: "hyper=bogus".into(),
    };
    assert!(matches!(init(&cfg), Err(InitError::LogLevel)));
}
