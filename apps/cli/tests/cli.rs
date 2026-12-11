//! CLI tests (T068; US3, FR-001, FR-004, FR-007, FR-007a, FR-008, FR-009).
//!
//! Source: contracts/internal-contracts.md §5 (commands, output, exit codes) and
//! services/control-api/api/v1/openapi.yaml. Each test runs the built binary against a mock
//! control API (httpmock). No test needs a running control API.
//!
//! Follow tests mock `GET /v1/runs/{id}` too: `follow` reads the run before the stream (T147).
//!
//! Exit codes: `0` completed (also `list`, and `get` of a running run), `2` stopped, `3` failed,
//! `1` usage, configuration, API, or connection error.

use std::process::{Command, Output};

use httpmock::prelude::*;
use serde_json::{Value, json};

const RUN_ID: &str = "0193a5b0-0000-7000-8000-000000000001";
/// Configuration variable for the API base URL.
const URL_ENV: &str = "CONTROL_API_URL";

/// Runs the CLI with `CONTROL_API_URL` set to `base_url`.
fn cli(base_url: &str, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cli"))
        .env(URL_ENV, base_url)
        .args(args)
        .output()
        .expect("run the cli")
}

/// Runs the CLI without any API base URL in the environment.
fn cli_without_config(args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_cli"))
        .env_remove(URL_ENV)
        .args(args)
        .output()
        .expect("run the cli")
}

fn stdout(out: &Output) -> String {
    String::from_utf8(out.stdout.clone()).expect("utf-8 stdout")
}

fn stderr(out: &Output) -> String {
    String::from_utf8(out.stderr.clone()).expect("utf-8 stderr")
}

fn json_lines(out: &Output) -> Vec<Value> {
    stdout(out)
        .lines()
        .map(|line| serde_json::from_str(line).expect("each stdout line is JSON"))
        .collect()
}

fn run_body(state: &str) -> Value {
    json!({
        "id": RUN_ID,
        "prompt": "hi",
        "state": state,
        "createdAt": "2026-01-01T00:00:00Z"
    })
}

fn chunk(seq: i64, text: &str) -> String {
    format!(
        "event: chunk\nid: {seq}\ndata: {}\n\n",
        json!({ "seq": seq, "text": text })
    )
}

fn state(state: &str, reason: Option<&str>) -> String {
    let data = match reason {
        Some(r) => json!({ "state": state, "failureReason": r }),
        None => json!({ "state": state }),
    };
    format!("event: state\ndata: {data}\n\n")
}

fn problem(status: u16, detail: &str) -> Value {
    json!({ "type": "about:blank", "title": "Error", "status": status, "detail": detail })
}

fn events_path() -> String {
    format!("/v1/runs/{RUN_ID}/events")
}

/// Mocks the event stream of `RUN_ID` with a complete SSE body.
fn mock_events<'a>(server: &'a MockServer, body: &str) -> httpmock::Mock<'a> {
    let body = body.to_owned();
    server.mock(|when, then| {
        when.method(GET).path(events_path());
        then.status(200)
            .header("content-type", "text/event-stream")
            .body(body);
    })
}

// ---------------------------------------------------------------------------------------------
// run
// ---------------------------------------------------------------------------------------------

#[test]
fn run_prints_the_text_as_it_arrives_and_exits_0_on_completed() {
    let server = MockServer::start();
    let start = server.mock(|when, then| {
        when.method(POST)
            .path("/v1/runs")
            .json_body(json!({ "prompt": "hi" }));
        then.status(201)
            .header("content-type", "application/json")
            .json_body(run_body("running"));
    });
    let events = mock_events(
        &server,
        &format!(
            ": keep-alive\n\n{}{}{}",
            chunk(1, "Hello"),
            chunk(2, ", world"),
            state("completed", None)
        ),
    );

    let out = cli(&server.base_url(), &["run", "hi"]);

    start.assert();
    events.assert();
    assert_eq!(out.status.code(), Some(0), "stderr: {}", stderr(&out));
    assert_eq!(stdout(&out), "Hello, world");
    let err = stderr(&out);
    assert!(err.contains(RUN_ID), "stderr names the run id: {err}");
    assert!(err.contains("completed"), "stderr names the state: {err}");
}

#[test]
fn run_output_json_prints_json_lines_run_chunks_state() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(POST).path("/v1/runs");
        then.status(201)
            .header("content-type", "application/json")
            .json_body(run_body("running"));
    });
    mock_events(
        &server,
        &format!(
            "{}{}{}",
            chunk(1, "a"),
            chunk(2, "b"),
            state("completed", None)
        ),
    );

    let out = cli(&server.base_url(), &["run", "hi", "--output", "json"]);

    assert_eq!(out.status.code(), Some(0), "stderr: {}", stderr(&out));
    let lines = json_lines(&out);
    assert_eq!(lines.len(), 4, "run, 2 chunks, state: {lines:?}");
    assert_eq!(lines[0]["type"], "run");
    assert_eq!(lines[0]["id"], RUN_ID);
    assert_eq!(lines[0]["state"], "running");
    assert_eq!(lines[1], json!({ "type": "chunk", "seq": 1, "text": "a" }));
    assert_eq!(lines[2], json!({ "type": "chunk", "seq": 2, "text": "b" }));
    assert_eq!(lines[3], json!({ "type": "state", "state": "completed" }));
}

#[test]
fn run_rejected_by_the_api_exits_1_with_the_problem_detail() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(POST).path("/v1/runs");
        then.status(429)
            .header("content-type", "application/json")
            .json_body(problem(429, "Too many running runs. Wait for one to end."));
    });

    let out = cli(&server.base_url(), &["run", "hi"]);

    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("Too many running runs"));
    assert_eq!(stdout(&out), "");
}

/// The detail for an empty prompt, the same in the CLI and the API (FR-002; services/control-api runs.rs).
const EMPTY_PROMPT: &str = "The prompt is empty. Enter a prompt.";

#[test]
fn run_with_an_empty_or_blank_prompt_exits_1_with_the_api_detail_and_creates_no_run() {
    // US1/AC3, FR-002: the contract requires a prompt of 1 or more characters. The CLI refuses an
    // empty or blank prompt before any request, with the same detail as the API.
    for prompt in ["", "   "] {
        let server = MockServer::start();
        let any = server.mock(|_, then| {
            then.status(500);
        });

        let out = cli(&server.base_url(), &["run", prompt]);

        any.assert_calls(0);
        assert_eq!(out.status.code(), Some(1), "prompt {prompt:?}");
        let err = stderr(&out);
        assert!(err.contains(EMPTY_PROMPT), "prompt {prompt:?}: {err}");
        assert_eq!(stdout(&out), "", "prompt {prompt:?}: no run, no text");
    }
}

#[test]
fn run_without_a_prompt_is_a_usage_error_exit_1() {
    let server = MockServer::start();
    let out = cli(&server.base_url(), &["run"]);
    assert_eq!(out.status.code(), Some(1));
}

// ---------------------------------------------------------------------------------------------
// follow
// ---------------------------------------------------------------------------------------------

#[test]
fn follow_exits_2_on_stopped_and_prints_no_text_after_the_stop() {
    let server = MockServer::start();
    mock_get(&server, run_body("running"));
    mock_events(
        &server,
        &format!(
            "{}{}{}",
            chunk(1, "part"),
            state("stopped", None),
            chunk(2, "late")
        ),
    );

    let out = cli(&server.base_url(), &["follow", RUN_ID]);

    assert_eq!(out.status.code(), Some(2), "stderr: {}", stderr(&out));
    assert_eq!(stdout(&out), "part");
    assert!(stderr(&out).contains("stopped"));
}

#[test]
fn follow_exits_3_on_failed_and_shows_the_failure_reason() {
    let server = MockServer::start();
    mock_get(&server, run_body("running"));
    mock_events(
        &server,
        &format!(
            "{}{}",
            chunk(1, "x"),
            state("failed", Some("The model call failed. Try again."))
        ),
    );

    let out = cli(&server.base_url(), &["follow", RUN_ID]);

    assert_eq!(out.status.code(), Some(3));
    assert_eq!(stdout(&out), "x");
    let err = stderr(&out);
    assert!(err.contains("failed"), "{err}");
    assert!(err.contains("The model call failed. Try again."), "{err}");
}

#[test]
fn follow_output_json_prints_chunk_and_state_lines() {
    let server = MockServer::start();
    mock_get(&server, run_body("running"));
    mock_events(
        &server,
        &format!("{}{}", chunk(1, "x"), state("failed", Some("Renew it."))),
    );

    let out = cli(&server.base_url(), &["--output", "json", "follow", RUN_ID]);

    assert_eq!(out.status.code(), Some(3));
    assert_eq!(
        json_lines(&out),
        vec![
            json!({ "type": "state", "state": "running" }),
            json!({ "type": "chunk", "seq": 1, "text": "x" }),
            json!({ "type": "state", "state": "failed", "failureReason": "Renew it." }),
        ]
    );
}

#[test]
fn follow_parses_crlf_line_ends_and_multi_line_data() {
    let server = MockServer::start();
    // One chunk whose JSON data is split over two `data:` lines (joined with "\n").
    let body = "event: chunk\r\nid: 1\r\ndata: {\"seq\": 1,\r\ndata: \"text\": \"ok\"}\r\n\r\n\
                event: state\r\ndata: {\"state\":\"completed\"}\r\n\r\n";
    mock_get(&server, run_body("completed"));
    mock_events(&server, body);

    let out = cli(&server.base_url(), &["follow", RUN_ID]);

    assert_eq!(out.status.code(), Some(0), "stderr: {}", stderr(&out));
    assert_eq!(stdout(&out), "ok");
}

#[test]
fn follow_reconnects_with_last_event_id_and_prints_each_chunk_once() {
    let server = MockServer::start();
    mock_get(&server, run_body("running"));
    // First connection: the stream ends before the run is final.
    let first = server.mock(|when, then| {
        when.method(GET)
            .path(events_path())
            .header_missing("last-event-id");
        then.status(200)
            .header("content-type", "text/event-stream")
            .body(chunk(1, "one "));
    });
    // Reconnect from seq 1. The server repeats seq 1; the CLI prints it once.
    let second = server.mock(|when, then| {
        when.method(GET)
            .path(events_path())
            .header("last-event-id", "1");
        then.status(200)
            .header("content-type", "text/event-stream")
            .body(format!(
                "{}{}{}",
                chunk(1, "one "),
                chunk(2, "two"),
                state("completed", None)
            ));
    });

    let out = cli(&server.base_url(), &["follow", RUN_ID]);

    first.assert();
    second.assert();
    assert_eq!(out.status.code(), Some(0), "stderr: {}", stderr(&out));
    assert_eq!(stdout(&out), "one two");
}

#[test]
fn follow_retries_a_reconnect_that_gets_a_declared_500_and_prints_each_chunk_once() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    let server = MockServer::start();
    mock_get(&server, run_body("running"));
    // First connection: the stream ends before the run is final.
    let first = server.mock(|when, then| {
        when.method(GET)
            .path(events_path())
            .header_missing("last-event-id");
        then.status(200)
            .header("content-type", "text/event-stream")
            .body(chunk(1, "one "));
    });
    // Reconnects from seq 1: the first gets the declared 500 (Problem), the next completes.
    let calls = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&calls);
    let reconnect = server.mock(|when, then| {
        when.method(GET)
            .path(events_path())
            .header("last-event-id", "1");
        then.respond_with(move |_| {
            if counter.fetch_add(1, Ordering::SeqCst) == 0 {
                return httpmock::HttpMockResponse::builder()
                    .status(500)
                    .header("content-type", "application/problem+json")
                    .body(problem(500, "The event stream failed. Try again.").to_string())
                    .build();
            }
            httpmock::HttpMockResponse::builder()
                .status(200)
                .header("content-type", "text/event-stream")
                .body(format!(
                    "{}{}{}",
                    chunk(1, "one "),
                    chunk(2, "two"),
                    state("completed", None)
                ))
                .build()
        });
    });

    let out = cli(&server.base_url(), &["follow", RUN_ID]);

    first.assert();
    reconnect.assert_calls(2);
    assert_eq!(out.status.code(), Some(0), "stderr: {}", stderr(&out));
    assert_eq!(stdout(&out), "one two");
}

/// T195: a control-api pod restart takes longer than 1.5 s. `follow` keeps the reconnect window
/// of the UI (about 30 s, bounded backoff), so it outlasts the restart and prints each chunk once.
#[test]
fn follow_outlasts_reconnects_that_fail_for_longer_than_1_5_s_and_prints_each_chunk_once() {
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    const OUTAGE: Duration = Duration::from_millis(2_500);
    let server = MockServer::start();
    mock_get(&server, run_body("running"));
    // First connection: one chunk, then the stream ends (the pod goes away).
    let first = server.mock(|when, then| {
        when.method(GET)
            .path(events_path())
            .header_missing("last-event-id");
        then.status(200)
            .header("content-type", "text/event-stream")
            .body(chunk(1, "one "));
    });
    // Reconnects from seq 1 fail (declared 500) until the outage is over, then the run completes.
    let outage_start: Arc<Mutex<Option<Instant>>> = Arc::new(Mutex::new(None));
    let start = Arc::clone(&outage_start);
    let reconnect = server.mock(|when, then| {
        when.method(GET)
            .path(events_path())
            .header("last-event-id", "1");
        then.respond_with(move |_| {
            let since = *start.lock().unwrap().get_or_insert_with(Instant::now);
            if since.elapsed() < OUTAGE {
                return httpmock::HttpMockResponse::builder()
                    .status(500)
                    .header("content-type", "application/problem+json")
                    .body(problem(500, "The event stream failed. Try again.").to_string())
                    .build();
            }
            httpmock::HttpMockResponse::builder()
                .status(200)
                .header("content-type", "text/event-stream")
                .body(format!(
                    "{}{}{}",
                    chunk(1, "one "),
                    chunk(2, "two"),
                    state("completed", None)
                ))
                .build()
        });
    });

    let out = cli(&server.base_url(), &["follow", RUN_ID]);

    first.assert();
    assert!(
        reconnect.calls() >= 2,
        "reconnects failed first, then one completed"
    );
    assert_eq!(out.status.code(), Some(0), "stderr: {}", stderr(&out));
    assert_eq!(stdout(&out), "one two", "each chunk once");
}

#[test]
fn follow_gives_up_with_exit_1_if_the_stream_keeps_ending_without_a_state() {
    let server = MockServer::start();
    mock_get(&server, run_body("running"));
    mock_events(&server, &chunk(1, "x"));

    let out = cli(&server.base_url(), &["follow", RUN_ID]);

    assert_eq!(out.status.code(), Some(1));
    assert_eq!(stdout(&out), "x", "the text is printed once");
}

#[test]
fn follow_unknown_run_exits_1_with_the_problem_detail() {
    let server = MockServer::start();
    // The real server answers 404 to both reads; the CLI reads the run first.
    let read = mock_problem(
        &server,
        GET,
        &format!("/v1/runs/{RUN_ID}"),
        404,
        "The run does not exist. Check the run id.",
    );
    let events = mock_problem(
        &server,
        GET,
        &events_path(),
        404,
        "The run does not exist. Check the run id.",
    );

    let out = cli(&server.base_url(), &["follow", RUN_ID]);

    read.assert();
    events.assert_calls(0);
    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("The run does not exist."));
}

// ---------------------------------------------------------------------------------------------
// follow: the current state first (T147; US3/AC2, FR-008). The real event stream sends a
// `state` event only for a final state, so no stream body below holds a `running` state.
// ---------------------------------------------------------------------------------------------

#[test]
fn follow_of_a_running_run_shows_state_running_first_in_text_mode() {
    let server = MockServer::start();
    let read = mock_get(&server, run_body("running"));
    mock_events(
        &server,
        &format!("{}{}", chunk(1, "x"), state("completed", None)),
    );

    let out = cli(&server.base_url(), &["follow", RUN_ID]);

    read.assert();
    assert_eq!(out.status.code(), Some(0), "stderr: {}", stderr(&out));
    assert_eq!(stdout(&out), "x", "stdout holds the answer text only");
    let err = stderr(&out);
    let lines: Vec<&str> = err.lines().collect();
    assert_eq!(lines, vec!["state: running", "state: completed"], "{err}");
}

#[test]
fn follow_of_a_running_run_prints_a_running_state_line_first_in_json_mode() {
    let server = MockServer::start();
    mock_get(&server, run_body("running"));
    mock_events(
        &server,
        &format!("{}{}", chunk(1, "x"), state("stopped", None)),
    );

    let out = cli(&server.base_url(), &["--output", "json", "follow", RUN_ID]);

    assert_eq!(out.status.code(), Some(2), "stderr: {}", stderr(&out));
    assert_eq!(
        json_lines(&out),
        vec![
            json!({ "type": "state", "state": "running" }),
            json!({ "type": "chunk", "seq": 1, "text": "x" }),
            json!({ "type": "state", "state": "stopped" }),
        ]
    );
    assert_eq!(stderr(&out), "", "no status lines in JSON mode");
}

#[test]
fn follow_of_a_final_run_keeps_the_output_of_the_stream_only() {
    for format in ["text", "json"] {
        let server = MockServer::start();
        mock_get(&server, run_body("completed"));
        mock_events(
            &server,
            &format!("{}{}", chunk(1, "x"), state("completed", None)),
        );

        let out = cli(&server.base_url(), &["--output", format, "follow", RUN_ID]);

        assert_eq!(out.status.code(), Some(0), "stderr: {}", stderr(&out));
        if format == "json" {
            assert_eq!(
                json_lines(&out),
                vec![
                    json!({ "type": "chunk", "seq": 1, "text": "x" }),
                    json!({ "type": "state", "state": "completed" }),
                ]
            );
        } else {
            assert_eq!(stdout(&out), "x");
            assert_eq!(stderr(&out), "state: completed\n");
        }
    }
}

#[test]
fn follow_reads_the_stream_if_the_first_read_gets_a_server_error() {
    let server = MockServer::start();
    let read = mock_problem(
        &server,
        GET,
        &format!("/v1/runs/{RUN_ID}"),
        500,
        "The run could not be read. Try again.",
    );
    mock_events(
        &server,
        &format!("{}{}", chunk(1, "x"), state("completed", None)),
    );

    let out = cli(&server.base_url(), &["follow", RUN_ID]);

    read.assert();
    assert_eq!(out.status.code(), Some(0), "stderr: {}", stderr(&out));
    assert_eq!(stdout(&out), "x");
    assert_eq!(stderr(&out), "state: completed\n");
}

// ---------------------------------------------------------------------------------------------
// list
// ---------------------------------------------------------------------------------------------

fn run_page() -> Value {
    json!({
        "items": [
            { "id": "run-b", "state": "running", "createdAt": "2026-01-02T00:00:00Z" },
            { "id": "run-a", "state": "completed", "createdAt": "2026-01-01T00:00:00Z" }
        ],
        "nextCursor": "c2"
    })
}

#[test]
fn list_prints_a_table_newest_first() {
    let server = MockServer::start();
    let list = server.mock(|when, then| {
        when.method(GET).path("/v1/runs");
        then.status(200)
            .header("content-type", "application/json")
            .json_body(run_page());
    });

    let out = cli(&server.base_url(), &["list"]);

    list.assert();
    assert_eq!(out.status.code(), Some(0), "stderr: {}", stderr(&out));
    let text = stdout(&out);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 3, "header and two rows: {text}");
    for column in ["ID", "STATE", "CREATED"] {
        assert!(lines[0].contains(column), "header: {}", lines[0]);
    }
    assert!(lines[1].starts_with("run-b") && lines[1].contains("running"));
    assert!(lines[2].starts_with("run-a") && lines[2].contains("completed"));
    assert!(stderr(&out).contains("c2"), "the next cursor is shown");
}

#[test]
fn list_passes_cursor_and_limit() {
    let server = MockServer::start();
    let list = server.mock(|when, then| {
        when.method(GET)
            .path("/v1/runs")
            .query_param("cursor", "c2")
            .query_param("limit", "5");
        then.status(200)
            .header("content-type", "application/json")
            .json_body(json!({ "items": [] }));
    });

    let out = cli(
        &server.base_url(),
        &["list", "--cursor", "c2", "--limit", "5"],
    );

    list.assert();
    assert_eq!(out.status.code(), Some(0), "stderr: {}", stderr(&out));
}

#[test]
fn list_output_json_prints_the_run_page() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(GET).path("/v1/runs");
        then.status(200)
            .header("content-type", "application/json")
            .json_body(run_page());
    });

    let out = cli(&server.base_url(), &["list", "--output", "json"]);

    assert_eq!(out.status.code(), Some(0));
    assert_eq!(json_lines(&out), vec![run_page()]);
}

#[test]
fn list_with_a_bad_cursor_prints_the_problem_and_exits_1() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(GET).path("/v1/runs");
        then.status(400)
            .header("content-type", "application/json")
            .json_body(problem(400, "The cursor is not valid."));
    });

    let out = cli(&server.base_url(), &["list", "--cursor", "x"]);

    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("The cursor is not valid."));
}

// ---------------------------------------------------------------------------------------------
// stop
// ---------------------------------------------------------------------------------------------

#[test]
fn stop_prints_the_final_state_and_exits_2() {
    let server = MockServer::start();
    let stop = server.mock(|when, then| {
        when.method(POST).path(format!("/v1/runs/{RUN_ID}/stop"));
        then.status(200)
            .header("content-type", "application/json")
            .json_body(run_body("stopped"));
    });

    let out = cli(&server.base_url(), &["stop", RUN_ID]);

    stop.assert();
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(stdout(&out).trim(), "stopped");
}

#[test]
fn stop_of_a_completed_run_exits_0_and_json_prints_the_run() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(POST).path(format!("/v1/runs/{RUN_ID}/stop"));
        then.status(200)
            .header("content-type", "application/json")
            .json_body(run_body("completed"));
    });

    let out = cli(&server.base_url(), &["stop", RUN_ID, "--output", "json"]);

    assert_eq!(out.status.code(), Some(0));
    assert_eq!(json_lines(&out), vec![run_body("completed")]);
    assert!(stderr(&out).contains(ALREADY_ENDED), "{}", stderr(&out));
}

/// The UI's text for a stop of an ended run (apps/ui/src/views/run.ts; US2/AC2).
const ALREADY_ENDED: &str = "The run already ended. Its state does not change.";

#[test]
fn stop_of_an_ended_run_tells_the_user_on_stderr_and_keeps_stdout_and_exit_code() {
    // US2/AC2, SC-004, FR-008: the same message as the UI; stdout and exit code do not change.
    for (state, code) in [("completed", 0), ("failed", 3)] {
        let server = MockServer::start();
        server.mock(|when, then| {
            when.method(POST).path(format!("/v1/runs/{RUN_ID}/stop"));
            then.status(200)
                .header("content-type", "application/json")
                .json_body(run_body(state));
        });

        let out = cli(&server.base_url(), &["stop", RUN_ID]);

        assert_eq!(out.status.code(), Some(code), "state {state}");
        assert_eq!(stdout(&out), format!("{state}\n"), "state {state}");
        let err = stderr(&out);
        assert!(err.contains(ALREADY_ENDED), "state {state}: {err}");
    }
}

#[test]
fn stop_of_a_running_run_does_not_say_already_ended() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(POST).path(format!("/v1/runs/{RUN_ID}/stop"));
        then.status(200)
            .header("content-type", "application/json")
            .json_body(run_body("stopped"));
    });

    let out = cli(&server.base_url(), &["stop", RUN_ID]);

    assert_eq!(out.status.code(), Some(2));
    assert!(!stderr(&out).contains(ALREADY_ENDED), "{}", stderr(&out));
}

#[test]
fn stop_unknown_run_exits_1() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(POST).path(format!("/v1/runs/{RUN_ID}/stop"));
        then.status(404)
            .header("content-type", "application/json")
            .json_body(problem(404, "The run does not exist. Check the run id."));
    });

    let out = cli(&server.base_url(), &["stop", RUN_ID]);

    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("The run does not exist."));
}

#[test]
fn stop_that_fails_on_the_server_prints_the_problem_and_exits_1() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(POST).path(format!("/v1/runs/{RUN_ID}/stop"));
        then.status(500)
            .header("content-type", "application/json")
            .json_body(problem(500, "The run could not be stopped. Try again."));
    });

    let out = cli(&server.base_url(), &["stop", RUN_ID]);

    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("The run could not be stopped. Try again."));
}

// ---------------------------------------------------------------------------------------------
// get
// ---------------------------------------------------------------------------------------------

fn mock_get<'a>(server: &'a MockServer, run: Value) -> httpmock::Mock<'a> {
    server.mock(|when, then| {
        when.method(GET).path(format!("/v1/runs/{RUN_ID}"));
        then.status(200)
            .header("content-type", "application/json")
            .json_body(run);
    })
}

fn mock_output(server: &MockServer) -> httpmock::Mock<'_> {
    server.mock(|when, then| {
        when.method(GET).path(format!("/v1/runs/{RUN_ID}/output"));
        then.status(200)
            .header("content-type", "application/json")
            .json_body(
                json!({ "items": [ { "seq": 1, "text": "so " }, { "seq": 2, "text": "far" } ] }),
            );
    })
}

#[test]
fn get_prints_state_and_output_so_far_and_exits_0_while_running() {
    let server = MockServer::start();
    let get = mock_get(&server, run_body("running"));
    let output = mock_output(&server);

    let out = cli(&server.base_url(), &["get", RUN_ID]);

    get.assert();
    output.assert();
    assert_eq!(out.status.code(), Some(0), "stderr: {}", stderr(&out));
    let text = stdout(&out);
    assert!(text.contains(RUN_ID), "{text}");
    assert!(text.contains("state: running"), "{text}");
    assert!(text.contains("prompt: hi"), "{text}");
    assert!(text.ends_with("so far\n"), "{text}");
}

#[test]
fn get_exit_code_follows_the_state() {
    for (state, code) in [("completed", 0), ("stopped", 2), ("failed", 3)] {
        let server = MockServer::start();
        mock_get(&server, run_body(state));
        mock_output(&server);

        let out = cli(&server.base_url(), &["get", RUN_ID]);

        assert_eq!(out.status.code(), Some(code), "state {state}");
    }
}

#[test]
fn get_output_json_prints_the_run_with_its_output() {
    let server = MockServer::start();
    let mut run = run_body("failed");
    run["failureReason"] = json!("Renew it.");
    mock_get(&server, run.clone());
    mock_output(&server);

    let out = cli(&server.base_url(), &["--output", "json", "get", RUN_ID]);

    assert_eq!(out.status.code(), Some(3));
    let mut expected = run;
    expected["output"] = json!("so far");
    assert_eq!(json_lines(&out), vec![expected]);
}

#[test]
fn get_unknown_run_exits_1() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(GET).path(format!("/v1/runs/{RUN_ID}"));
        then.status(404)
            .header("content-type", "application/json")
            .json_body(problem(404, "The run does not exist. Check the run id."));
    });

    let out = cli(&server.base_url(), &["get", RUN_ID]);

    assert_eq!(out.status.code(), Some(1));
    assert!(stderr(&out).contains("The run does not exist."));
}

// ---------------------------------------------------------------------------------------------
// Configuration, usage and connection errors
// ---------------------------------------------------------------------------------------------

#[test]
fn without_a_configured_api_url_the_cli_exits_1_and_names_the_setting() {
    let out = cli_without_config(&["list"]);

    assert_eq!(out.status.code(), Some(1));
    let err = stderr(&out);
    assert!(err.contains(URL_ENV), "{err}");
    assert!(err.contains("--api-url"), "{err}");
}

#[test]
fn the_api_url_flag_works_without_the_environment_variable() {
    let server = MockServer::start();
    let list = server.mock(|when, then| {
        when.method(GET).path("/v1/runs");
        then.status(200)
            .header("content-type", "application/json")
            .json_body(json!({ "items": [] }));
    });

    let out = cli_without_config(&["--api-url", &server.base_url(), "list"]);

    list.assert();
    assert_eq!(out.status.code(), Some(0), "stderr: {}", stderr(&out));
}

#[test]
fn the_api_url_flag_overrides_the_environment_variable() {
    let server = MockServer::start();
    let list = server.mock(|when, then| {
        when.method(GET).path("/v1/runs");
        then.status(200)
            .header("content-type", "application/json")
            .json_body(json!({ "items": [] }));
    });

    let out = cli(
        "http://127.0.0.1:9",
        &["list", "--api-url", &server.base_url()],
    );

    list.assert();
    assert_eq!(out.status.code(), Some(0), "stderr: {}", stderr(&out));
}

#[test]
fn an_unknown_command_is_a_usage_error_exit_1() {
    let out = cli("http://127.0.0.1:9", &["frobnicate"]);
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn an_unknown_output_format_is_a_usage_error_exit_1() {
    let out = cli("http://127.0.0.1:9", &["list", "--output", "yaml"]);
    assert_eq!(out.status.code(), Some(1));
}

#[test]
fn help_exits_0() {
    let out = cli_without_config(&["--help"]);
    assert_eq!(out.status.code(), Some(0));
    let text = stdout(&out);
    for command in ["run", "list", "follow", "stop", "get"] {
        assert!(text.contains(command), "help lists {command}: {text}");
    }
}

#[test]
fn an_unreachable_api_is_a_connection_error_exit_1() {
    // Port 9 (discard) on localhost: nothing listens in the test environment.
    for args in [
        vec!["list"],
        vec!["run", "hi"],
        vec!["follow", RUN_ID],
        vec!["stop", RUN_ID],
        vec!["get", RUN_ID],
    ] {
        let out = cli("http://127.0.0.1:9", &args);
        assert_eq!(out.status.code(), Some(1), "{args:?}");
        assert!(!stderr(&out).is_empty(), "{args:?}: an error message");
    }
}

// ---------------------------------------------------------------------------------------------
// State running in text mode (T145; US1/AC1 from the CLI, SC-004)
// ---------------------------------------------------------------------------------------------

/// The stderr lines that are equal to `line`.
fn count_lines(text: &str, line: &str) -> usize {
    text.lines().filter(|l| *l == line).count()
}

fn mock_start(server: &MockServer) -> httpmock::Mock<'_> {
    server.mock(|when, then| {
        when.method(POST).path("/v1/runs");
        then.status(201)
            .header("content-type", "application/json")
            .json_body(run_body("running"));
    })
}

#[test]
fn run_text_shows_state_running_on_stderr_before_the_final_state() {
    let server = MockServer::start();
    mock_start(&server);
    mock_events(
        &server,
        &format!("{}{}", chunk(1, "Hello"), state("completed", None)),
    );

    let out = cli(&server.base_url(), &["run", "hi"]);

    assert_eq!(out.status.code(), Some(0), "stderr: {}", stderr(&out));
    assert_eq!(stdout(&out), "Hello", "stdout holds the answer text only");
    let err = stderr(&out);
    let lines: Vec<&str> = err.lines().collect();
    let running = lines.iter().position(|l| *l == "state: running");
    let completed = lines.iter().position(|l| *l == "state: completed");
    assert!(running.is_some(), "stderr shows state: running: {err}");
    assert!(running < completed, "running before completed: {err}");
    assert_eq!(count_lines(&err, "state: running"), 1, "{err}");
}

#[test]
fn run_does_not_read_the_run_again_before_the_stream() {
    let server = MockServer::start();
    mock_start(&server);
    let read = mock_get(&server, run_body("running"));
    mock_events(
        &server,
        &format!("{}{}", chunk(1, "x"), state("completed", None)),
    );

    let out = cli(&server.base_url(), &["run", "hi"]);

    read.assert_calls(0);
    assert_eq!(out.status.code(), Some(0), "stderr: {}", stderr(&out));
    assert_eq!(stdout(&out), "x");
    assert_eq!(count_lines(&stderr(&out), "state: running"), 1);
}

#[test]
fn follow_text_shows_state_running_once_from_the_run_read() {
    let server = MockServer::start();
    mock_get(&server, run_body("running"));
    mock_events(
        &server,
        &format!("{}{}", chunk(1, "x"), state("stopped", None)),
    );

    let out = cli(&server.base_url(), &["follow", RUN_ID]);

    assert_eq!(out.status.code(), Some(2), "stderr: {}", stderr(&out));
    assert_eq!(stdout(&out), "x");
    let err = stderr(&out);
    assert_eq!(count_lines(&err, "state: running"), 1, "{err}");
    assert_eq!(count_lines(&err, "state: stopped"), 1, "{err}");
}

#[test]
fn json_mode_keeps_stdout_and_writes_nothing_on_stderr_for_state_running() {
    let server = MockServer::start();
    mock_start(&server);
    mock_events(
        &server,
        &format!("{}{}", chunk(1, "x"), state("completed", None)),
    );

    let out = cli(&server.base_url(), &["--output", "json", "run", "hi"]);

    assert_eq!(out.status.code(), Some(0), "stderr: {}", stderr(&out));
    let lines = json_lines(&out);
    assert_eq!(lines.len(), 3, "run, chunk, state: {lines:?}");
    assert_eq!(lines[0]["type"], "run");
    assert_eq!(lines[1], json!({ "type": "chunk", "seq": 1, "text": "x" }));
    assert_eq!(lines[2], json!({ "type": "state", "state": "completed" }));
    assert_eq!(stderr(&out), "", "no status lines in JSON mode");
}

// ---------------------------------------------------------------------------------------------
// Errors as JSON with --output json (T146; FR-009, internal-contracts §5)
// ---------------------------------------------------------------------------------------------

/// The one stderr line of a failed JSON-mode command, parsed. Stdout must be empty.
fn json_error(out: &Output) -> Value {
    assert_eq!(out.status.code(), Some(1), "stderr: {}", stderr(out));
    assert_eq!(stdout(out), "", "no stdout on an error");
    let err = stderr(out);
    let lines: Vec<&str> = err.lines().collect();
    assert_eq!(lines.len(), 1, "one stderr line: {err}");
    assert!(
        lines[0].starts_with(r#"{"type":"error","#),
        "type first: {err}"
    );
    let value: Value = serde_json::from_str(lines[0]).expect("the stderr line is JSON");
    assert_eq!(value["type"], "error", "{value}");
    assert!(
        value["detail"].as_str().is_some_and(|d| !d.is_empty()),
        "{value}"
    );
    value
}

/// Mocks one API answer with a Problem body.
fn mock_problem<'a>(
    server: &'a MockServer,
    method: httpmock::Method,
    path: &str,
    status: u16,
    detail: &str,
) -> httpmock::Mock<'a> {
    let path = path.to_owned();
    let body = problem(status, detail);
    server.mock(|when, then| {
        when.method(method).path(path);
        then.status(status)
            .header("content-type", "application/json")
            .json_body(body);
    })
}

#[test]
fn json_mode_writes_an_api_error_as_one_json_line_on_stderr() {
    let stop_path = format!("/v1/runs/{RUN_ID}/stop");
    let get_path = format!("/v1/runs/{RUN_ID}");
    let cases: Vec<(Vec<&str>, httpmock::Method, String, u16, &str)> = vec![
        (
            vec!["run", "hi"],
            POST,
            "/v1/runs".into(),
            429,
            "Too many running runs. Wait for one to end.",
        ),
        (
            vec!["follow", RUN_ID],
            GET,
            get_path.clone(),
            404,
            "The run does not exist. Check the run id.",
        ),
        (
            vec!["get", RUN_ID],
            GET,
            get_path,
            404,
            "The run does not exist. Check the run id.",
        ),
        (
            vec!["stop", RUN_ID],
            POST,
            stop_path,
            500,
            "The run could not be stopped. Try again.",
        ),
        (
            vec!["list", "--cursor", "x"],
            GET,
            "/v1/runs".into(),
            400,
            "The cursor is not valid.",
        ),
    ];
    for (args, method, path, status, detail) in cases {
        let server = MockServer::start();
        mock_problem(&server, method, &path, status, detail);
        let mut full = vec!["--output", "json"];
        full.extend(&args);

        let out = cli(&server.base_url(), &full);

        let error = json_error(&out);
        assert_eq!(
            error,
            json!({ "type": "error", "status": status, "detail": detail }),
            "{args:?}"
        );
    }
}

#[test]
fn json_mode_writes_an_empty_prompt_error_without_status() {
    for prompt in ["", "  "] {
        let server = MockServer::start();
        let start = mock_problem(&server, POST, "/v1/runs", 400, EMPTY_PROMPT);

        let out = cli(&server.base_url(), &["--output", "json", "run", prompt]);

        let error = json_error(&out);
        assert_eq!(
            error,
            json!({ "type": "error", "detail": EMPTY_PROMPT }),
            "{prompt:?}"
        );
        start.assert_calls(0);
    }
}

#[test]
fn json_mode_writes_a_connection_error_without_status() {
    for args in [
        vec!["list"],
        vec!["run", "hi"],
        vec!["follow", RUN_ID],
        vec!["stop", RUN_ID],
        vec!["get", RUN_ID],
    ] {
        let mut full = vec!["--output", "json"];
        full.extend(&args);

        let out = cli("http://127.0.0.1:9", &full);

        let error = json_error(&out);
        assert!(error.get("status").is_none(), "{args:?}: {error}");
        assert!(
            error["detail"].as_str().unwrap().contains("127.0.0.1:9"),
            "{args:?}: {error}"
        );
    }
}

#[test]
fn json_mode_writes_a_lost_stream_as_an_error_line_without_status() {
    let server = MockServer::start();
    mock_get(&server, run_body("running"));
    mock_events(&server, &chunk(1, "x"));

    let out = cli(&server.base_url(), &["--output", "json", "follow", RUN_ID]);

    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        json_lines(&out),
        vec![
            json!({ "type": "state", "state": "running" }),
            json!({ "type": "chunk", "seq": 1, "text": "x" }),
        ],
        "stdout keeps the chunk lines"
    );
    let err = stderr(&out);
    assert_eq!(err.lines().count(), 1, "{err}");
    let error: Value = serde_json::from_str(err.trim_end()).expect("JSON error line");
    assert_eq!(error["type"], "error");
    assert!(error.get("status").is_none(), "{error}");
    assert!(
        error["detail"].as_str().unwrap().contains(RUN_ID),
        "{error}"
    );
}

#[test]
fn json_mode_writes_a_configuration_error_as_json() {
    let out = cli_without_config(&["--output", "json", "list"]);

    let error = json_error(&out);
    assert!(error.get("status").is_none(), "{error}");
    assert!(
        error["detail"].as_str().unwrap().contains(URL_ENV),
        "{error}"
    );
}

#[test]
fn text_mode_keeps_the_error_prefix() {
    let server = MockServer::start();
    mock_problem(
        &server,
        POST,
        "/v1/runs",
        429,
        "Too many running runs. Wait for one to end.",
    );

    let out = cli(&server.base_url(), &["run", "hi"]);

    assert_eq!(out.status.code(), Some(1));
    assert_eq!(
        stderr(&out),
        "error: Too many running runs. Wait for one to end. (429 Error)\n"
    );
}

#[test]
fn get_of_a_failed_run_shows_the_failure_reason_and_end_time() {
    let server = MockServer::start();
    let mut run = run_body("failed");
    run["failureReason"] = json!("The model is not reachable.");
    run["endedAt"] = json!("2026-01-01T00:01:00Z");
    mock_get(&server, run);
    mock_output(&server);

    let out = cli(&server.base_url(), &["get", RUN_ID]);

    assert_eq!(out.status.code(), Some(3), "stderr: {}", stderr(&out));
    let text = stdout(&out);
    assert!(
        text.contains("failure reason: The model is not reachable.\n"),
        "{text}"
    );
    assert!(text.contains("ended: 2026-01-01T00:01:00Z\n"), "{text}");
}

#[test]
fn an_api_error_with_a_body_that_is_not_json_exits_1_without_printing_the_body() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(POST).path("/v1/runs");
        then.status(500)
            .header("content-type", "text/plain")
            .body("boom");
    });

    let out = cli(&server.base_url(), &["run", "hi"]);

    assert_eq!(out.status.code(), Some(1));
    assert!(
        stderr(&out).contains("The API answer is not valid JSON"),
        "{}",
        stderr(&out)
    );
    assert!(!stderr(&out).contains("boom"), "{}", stderr(&out));
    assert_eq!(stdout(&out), "");
}

#[test]
fn an_undeclared_status_with_a_problem_body_shows_the_problem_detail() {
    let server = MockServer::start();
    server.mock(|when, then| {
        when.method(POST).path("/v1/runs");
        then.status(418)
            .header("content-type", "application/json")
            .json_body(problem(418, "The API is a teapot today."));
    });

    let out = cli(&server.base_url(), &["run", "hi"]);

    assert_eq!(out.status.code(), Some(1));
    assert!(
        stderr(&out).contains("The API is a teapot today. (418"),
        "{}",
        stderr(&out)
    );
}
