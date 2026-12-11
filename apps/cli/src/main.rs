//! Command-line client of the control API (T071; US3, FR-001, FR-003, FR-004, FR-007, FR-007a,
//! FR-008, FR-009). Contract: specs/001-tracer-bullet/contracts/internal-contracts.md §5.
//!
//! Commands: `run`, `list`, `follow`, `stop`, `get`. Each uses the generated client
//! (`client.rs`), so the CLI and the UI share one public interface.
//!
//! Configuration: the API base URL comes from `--api-url` or `CONTROL_API_URL` (the flag
//! wins). There is no default host. The public API has no client credential: the control API
//! acts as its configured owner, the same as for the UI.
//!
//! Output: text by default; `--output json` prints JSON (one value) or JSON lines (`run`,
//! `follow`). In text mode stdout holds only the run's text (or the table, the state); status
//! lines go to stderr, e.g. `run <id> started` and `state: running` (once), then the final
//! `state: <state>`. `follow` reads the run first (`GET /v1/runs/{id}`), as the UI does, because
//! the event stream sends only the final state: if the run is running, text mode prints
//! `state: running` on stderr and JSON mode prints `{"type":"state","state":"running"}`.
//!
//! Errors go to stderr: `error: <text>` in text mode; with `--output json`, one JSON line
//! `{"type":"error","status":429,"detail":"..."}` (`status` only if the API answered).
//!
//! Exit codes: `0` completed (also `list`, and `get` of a running run), `2` stopped, `3` failed,
//! `1` usage, configuration, API, or connection error.

mod client;
mod sse;

use std::io::{IsTerminal, Write};
use std::process::ExitCode;
use std::time::Duration;

use clap::{Parser, Subcommand, ValueEnum};
use futures_util::StreamExt;
use serde_json::{Value, json};

use client::Client;
use client::types::{Problem, Run, RunState, StartRun};
use sse::{SseEvent, SseParser};

/// Environment variable with the API base URL.
const URL_ENV: &str = "CONTROL_API_URL";
/// Connect timeout of each request.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
/// Total timeout of a plain (not streamed) request.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// The event stream sends a keep-alive comment every 15 s; a longer silence means a lost stream.
const STREAM_READ_TIMEOUT: Duration = Duration::from_secs(60);
/// Waits before each reconnect in a row without a new chunk; then `follow` gives up. The same
/// bounded backoff as the UI (`DEFAULT_RECONNECT_DELAYS_MS` in apps/ui/src/views/run.ts): about
/// 30 s in total, so `follow` outlasts a control-api pod restart (T195). A new chunk restores them.
const RECONNECT_DELAYS: [Duration; 6] = [
    Duration::from_millis(500),
    Duration::from_millis(1_000),
    Duration::from_millis(2_000),
    Duration::from_millis(4_000),
    Duration::from_millis(8_000),
    Duration::from_millis(15_000),
];

const EXIT_ERROR: u8 = 1;
/// `stop` of a run that already ended; the same text as the UI (apps/ui/src/views/run.ts).
const ALREADY_ENDED: &str = "The run already ended. Its state does not change.";

#[derive(Debug, Parser)]
#[command(
    name = "cli",
    version,
    about = "Start, follow, list, get, and stop agent runs through the control API.",
    after_help = "Exit codes: 0 completed (also list, and get of a running run), 2 stopped, 3 failed, 1 usage, configuration, API, or connection error."
)]
struct Cli {
    /// Base URL of the control API, e.g. http://localhost:8080.
    #[arg(long, global = true, value_name = "URL", env = URL_ENV, hide_env_values = true)]
    api_url: Option<String>,

    /// Output format.
    #[arg(long, global = true, value_enum, default_value_t = Format::Text)]
    output: Format,

    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Format {
    /// Text for people.
    Text,
    /// JSON, or JSON lines for streams.
    Json,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Start a run, then print its output until it ends.
    Run {
        /// The prompt.
        prompt: String,
    },
    /// List runs, newest first (one page).
    List {
        /// Cursor of the page, from the previous page.
        #[arg(long)]
        cursor: Option<String>,
        /// Maximum number of runs on the page (1 or more).
        #[arg(long)]
        limit: Option<std::num::NonZeroU32>,
    },
    /// Print the output of a run from the start until it ends.
    Follow {
        /// Run ID.
        id: String,
    },
    /// Stop a run and print its final state.
    Stop {
        /// Run ID.
        id: String,
    },
    /// Print the state of a run and its output so far.
    Get {
        /// Run ID.
        id: String,
    },
}

/// An error that ends the CLI with exit code 1. It goes to stderr: `error: <message>` in text
/// mode, one JSON line in JSON mode (contract §5).
#[derive(Debug)]
struct CliError {
    /// The text-mode message.
    message: String,
    /// The HTTP status of the API answer that caused the error; `None` if no answer did
    /// (configuration, connection, or a lost stream).
    status: Option<u16>,
    /// The JSON-mode detail, if it differs from the message (e.g. the Problem `detail`).
    detail: Option<String>,
}

impl CliError {
    fn new(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            status: None,
            detail: None,
        }
    }

    /// The error line of `--output json`: `{"type":"error","status"?,"detail"}`, in this order.
    fn json_line(&self) -> String {
        #[derive(serde::Serialize)]
        struct Line<'a> {
            r#type: &'static str,
            #[serde(skip_serializing_if = "Option::is_none")]
            status: Option<u16>,
            detail: &'a str,
        }
        let line = Line {
            r#type: "error",
            status: self.status,
            detail: self.detail.as_deref().unwrap_or(&self.message),
        };
        serde_json::to_string(&line).expect("an error line serializes")
    }
}

impl From<std::io::Error> for CliError {
    fn from(e: std::io::Error) -> Self {
        Self::new(format!("Cannot write the output: {e}"))
    }
}

type CliResult<T> = Result<T, CliError>;

#[tokio::main(flavor = "current_thread")]
async fn main() -> ExitCode {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        Err(e) => {
            let _ = e.print();
            // clap uses 0 for --help and --version and 2 for usage errors; the contract uses 1.
            return ExitCode::from(if e.exit_code() == 0 { 0 } else { EXIT_ERROR });
        }
    };
    let format = cli.output;
    match execute(cli).await {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            match format {
                Format::Text => eprintln!("error: {}", e.message),
                Format::Json => eprintln!("{}", e.json_line()),
            }
            ExitCode::from(EXIT_ERROR)
        }
    }
}

/// Runs the command and returns the exit code.
async fn execute(cli: Cli) -> CliResult<u8> {
    let api = Api::from_config(cli.api_url.as_deref())?;
    let mut out = Printer::new(cli.output);
    match cli.command {
        Command::Run { prompt } => run(&api, &mut out, prompt).await,
        Command::List { cursor, limit } => list(&api, &mut out, cursor, limit).await,
        Command::Follow { id } => follow_command(&api, &mut out, &id).await,
        Command::Stop { id } => stop(&api, &mut out, &id).await,
        Command::Get { id } => get(&api, &mut out, &id).await,
    }
}

/// Exit code for a run state.
fn exit_code(state: RunState) -> u8 {
    match state {
        RunState::Running | RunState::Completed => 0,
        RunState::Stopped => 2,
        RunState::Failed => 3,
    }
}

/// The two generated clients: one with a total timeout, one for the event stream.
struct Api {
    url: String,
    requests: Client,
    stream: Client,
}

impl Api {
    fn from_config(url: Option<&str>) -> CliResult<Self> {
        let url = url.map(str::trim).filter(|u| !u.is_empty()).ok_or_else(|| {
            CliError::new(format!(
                "No API base URL. Set {URL_ENV} or pass --api-url, e.g. --api-url http://localhost:8080."
            ))
        })?;
        let parsed = reqwest::Url::parse(url)
            .map_err(|e| CliError::new(format!("The API base URL \"{url}\" is not valid: {e}.")))?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(CliError::new(format!(
                "The API base URL \"{url}\" must start with http:// or https://."
            )));
        }
        let url = url.trim_end_matches('/').to_owned();
        let build = |builder: reqwest::ClientBuilder| {
            builder
                .connect_timeout(CONNECT_TIMEOUT)
                .build()
                .map_err(|e| CliError::new(format!("Cannot create the HTTP client: {e}")))
        };
        let requests = build(reqwest::Client::builder().timeout(REQUEST_TIMEOUT))?;
        let stream = build(reqwest::Client::builder().read_timeout(STREAM_READ_TIMEOUT))?;
        Ok(Self {
            requests: Client::new_with_client(&url, requests),
            stream: Client::new_with_client(&url, stream),
            url,
        })
    }

    /// A readable message for a failed API call.
    async fn error<E: AsProblem + std::fmt::Debug>(
        &self,
        e: progenitor_client::Error<E>,
    ) -> CliError {
        use progenitor_client::Error;
        match e {
            Error::CommunicationError(e)
            | Error::InvalidUpgrade(e)
            | Error::ResponseBodyError(e) => CliError::new(format!(
                "Cannot reach the API at {}: {}",
                self.url,
                error_chain(&e)
            )),
            Error::ErrorResponse(response) => {
                let status = response.status();
                match response.into_inner().problem() {
                    Some(p) => problem_error(status.as_u16(), p),
                    None => status_error(status),
                }
            }
            Error::UnexpectedResponse(response) => {
                let status = response.status();
                match response.json::<Problem>().await {
                    Ok(p) => problem_error(status.as_u16(), &p),
                    Err(_) => status_error(status),
                }
            }
            // A declared status whose body is not the declared JSON, e.g. a proxy error page.
            // Do not print the body: it is not an API message.
            Error::InvalidResponsePayload(_, e) => {
                CliError::new(format!("The API answer is not valid JSON: {e}"))
            }
            other => CliError::new(format!("The API call failed: {other}")),
        }
    }
}

/// An API answer with a Problem body. The JSON detail is the Problem `detail` (or `title`).
fn problem_error(status: u16, p: &Problem) -> CliError {
    let message = match &p.detail {
        Some(detail) => format!("{detail} ({status} {})", p.title),
        None => format!("{} ({status})", p.title),
    };
    CliError {
        message,
        status: Some(status),
        detail: Some(p.detail.clone().unwrap_or_else(|| p.title.clone())),
    }
}

/// An API answer without a Problem body.
fn status_error(status: reqwest::StatusCode) -> CliError {
    CliError {
        message: format!("The API answered {status}."),
        status: Some(status.as_u16()),
        detail: None,
    }
}

/// The error and its sources, e.g. "error sending request: connection refused".
fn error_chain(e: &dyn std::error::Error) -> String {
    let mut text = e.to_string();
    let mut source = e.source();
    while let Some(s) = source {
        text.push_str(": ");
        text.push_str(&s.to_string());
        source = s.source();
    }
    text
}

/// The error body types of the generated client: `Problem`, or `()` if none is declared.
trait AsProblem {
    fn problem(&self) -> Option<&Problem>;
}

impl AsProblem for Problem {
    fn problem(&self) -> Option<&Problem> {
        Some(self)
    }
}

impl AsProblem for () {
    fn problem(&self) -> Option<&Problem> {
        None
    }
}

/// Writes results to stdout and status lines to stderr.
struct Printer {
    format: Format,
    stdout: std::io::Stdout,
    /// Text mode: the last byte written to stdout, if any.
    last_byte: Option<u8>,
    /// Text mode: `state: running` is on stderr already.
    running_shown: bool,
}

impl Printer {
    fn new(format: Format) -> Self {
        Self {
            format,
            stdout: std::io::stdout(),
            last_byte: None,
            running_shown: false,
        }
    }

    fn json(&self) -> bool {
        self.format == Format::Json
    }

    /// Writes text to stdout as is and flushes it, so the user sees each part as it arrives.
    fn text(&mut self, text: &str) -> CliResult<()> {
        let mut lock = self.stdout.lock();
        lock.write_all(text.as_bytes())?;
        lock.flush()?;
        if let Some(&b) = text.as_bytes().last() {
            self.last_byte = Some(b);
        }
        Ok(())
    }

    /// Writes one JSON value as one line.
    fn json_line(&mut self, value: &Value) -> CliResult<()> {
        let line = serde_json::to_string(value).expect("a JSON value serializes");
        self.text(&format!("{line}\n"))
    }

    /// Writes a status line to stderr. In a terminal, it starts on a new line after the text.
    fn status(&mut self, line: &str) {
        if self.last_byte.is_some_and(|b| b != b'\n') && self.stdout.is_terminal() {
            eprintln!();
        }
        eprintln!("{line}");
    }

    /// Text mode: writes `state: running` to stderr, once per command (US1/AC1). JSON mode
    /// shows the state in its own lines (`run`, or the first `state` of `follow`), so this
    /// writes nothing there.
    fn running(&mut self) {
        if !self.json() && !self.running_shown {
            self.running_shown = true;
            self.status(&format!("state: {}", RunState::Running));
        }
    }
}

fn to_value<T: serde::Serialize>(value: &T) -> Value {
    serde_json::to_value(value).expect("an API type serializes")
}

/// Writes the final state: a JSON line, or a status line in text mode.
fn print_state(out: &mut Printer, state: RunState, reason: Option<&str>) -> CliResult<()> {
    if out.json() {
        let mut line = json!({ "type": "state", "state": state });
        if let Some(reason) = reason {
            line["failureReason"] = json!(reason);
        }
        return out.json_line(&line);
    }
    out.status(&format!("state: {state}"));
    if let Some(reason) = reason {
        out.status(&format!("failure reason: {reason}"));
    }
    Ok(())
}

/// `run "<prompt>"`: start, then follow until a final state.
async fn run(api: &Api, out: &mut Printer, prompt: String) -> CliResult<u8> {
    // The contract requires a prompt of 1 or more characters. Same message as the API.
    if prompt.trim().is_empty() {
        return Err(CliError::new("The prompt is empty. Enter a prompt."));
    }
    let prompt = prompt
        .try_into()
        .map_err(|e| CliError::new(format!("The prompt is not valid: {e}")))?;
    let run = match api
        .requests
        .runs_start()
        .body(StartRun { prompt })
        .send()
        .await
    {
        Ok(run) => run.into_inner(),
        Err(e) => return Err(api.error(e).await),
    };
    if out.json() {
        let mut line = to_value(&run);
        line["type"] = json!("run");
        out.json_line(&line)?;
    } else {
        out.status(&format!("run {} started", run.id));
        if run.state == RunState::Running {
            out.running();
        }
    }
    follow(api, out, &run.id).await
}

/// `follow <id>`: show the current state, then the output from the start until the run ends.
///
/// The event stream sends a `state` event only for a final state, so the current state comes
/// from `GET /v1/runs/{id}` first, as in the UI (apps/ui/src/views/run.ts). A running run shows
/// `state: running` (text, stderr) or a `running` state line (JSON, stdout). A final run shows
/// nothing here: the stream sends its final state. A client error (e.g. `404`) ends the command;
/// a lost connection or a server error leaves the state to the stream, which retries.
async fn follow_command(api: &Api, out: &mut Printer, id: &str) -> CliResult<u8> {
    match api.requests.runs_get().id(id).send().await {
        Ok(run) if run.state == RunState::Running => {
            if out.json() {
                out.json_line(&json!({ "type": "state", "state": RunState::Running }))?;
            } else {
                out.running();
            }
        }
        Ok(_) => {}
        Err(e) if retryable(&e) => {}
        Err(e) => return Err(api.error(e).await),
    }
    follow(api, out, id).await
}

/// Prints the output of a run from the start until it ends. Reconnects with `Last-Event-ID`
/// if the stream ends early; each chunk is printed once (by `seq`).
async fn follow(api: &Api, out: &mut Printer, id: &str) -> CliResult<u8> {
    let mut last_seq: i64 = 0;
    let mut failures: usize = 0;
    loop {
        let mut request = api.stream.runs_events().id(id);
        if last_seq > 0 {
            request = request.last_event_id(last_seq.to_string());
        }
        let mut progress = false;
        let lost = match request.send().await {
            Ok(response) => {
                let mut stream = response.into_inner();
                let mut parser = SseParser::default();
                let mut events = Vec::new();
                loop {
                    match stream.next().await {
                        Some(Ok(bytes)) => {
                            parser.push(&bytes, &mut events);
                            for event in events.drain(..) {
                                match handle_event(out, &event, &mut last_seq)? {
                                    Step::Final(code) => return Ok(code),
                                    Step::Chunk => progress = true,
                                    Step::Ignored => {}
                                }
                            }
                        }
                        Some(Err(e)) => break CliError::new(error_chain(&e)),
                        None => break CliError::new("the stream ended before the run ended"),
                    }
                }
            }
            Err(e) if retryable(&e) => api.error(e).await,
            Err(e) => return Err(api.error(e).await),
        };
        if progress {
            failures = 0;
        }
        let Some(delay) = RECONNECT_DELAYS.get(failures) else {
            // The status of the last failed reconnect, if the API answered it (e.g. a 500).
            return Err(CliError {
                status: lost.status,
                ..CliError::new(format!(
                    "The live output of run {id} stopped before the run ended ({}). \
                     Run `cli follow {id}` to try again.",
                    lost.message
                ))
            });
        };
        failures += 1;
        tokio::time::sleep(*delay).await;
    }
}

/// A lost connection or a server error (5xx, declared or not) may pass, so the stream
/// reconnects. A client error (e.g. the declared 404 of an unknown run) is final.
fn retryable<E>(e: &progenitor_client::Error<E>) -> bool {
    use progenitor_client::Error;
    match e {
        Error::CommunicationError(_) | Error::ResponseBodyError(_) => true,
        Error::ErrorResponse(r) => r.status().is_server_error(),
        Error::UnexpectedResponse(r) => r.status().is_server_error(),
        _ => false,
    }
}

enum Step {
    Chunk,
    Final(u8),
    Ignored,
}

/// Prints a `chunk` event (if new) or a final `state` event. Other events are ignored, also a
/// `running` state event: the server does not send one, and the caller showed that state.
fn handle_event(out: &mut Printer, event: &SseEvent, last_seq: &mut i64) -> CliResult<Step> {
    let Ok(data) = serde_json::from_str::<Value>(&event.data) else {
        return Ok(Step::Ignored);
    };
    match event.event.as_str() {
        "chunk" => {
            let (Some(seq), Some(text)) = (data["seq"].as_i64(), data["text"].as_str()) else {
                return Ok(Step::Ignored);
            };
            if seq <= *last_seq {
                return Ok(Step::Ignored);
            }
            *last_seq = seq;
            if out.json() {
                out.json_line(&json!({ "type": "chunk", "seq": seq, "text": text }))?;
            } else {
                out.text(text)?;
            }
            Ok(Step::Chunk)
        }
        "state" => {
            let Some(state) = data["state"]
                .as_str()
                .and_then(|s| s.parse::<RunState>().ok())
            else {
                return Ok(Step::Ignored);
            };
            if state == RunState::Running {
                return Ok(Step::Ignored);
            }
            print_state(out, state, data["failureReason"].as_str())?;
            Ok(Step::Final(exit_code(state)))
        }
        _ => Ok(Step::Ignored),
    }
}

/// `list`: one page of runs, newest first.
async fn list(
    api: &Api,
    out: &mut Printer,
    cursor: Option<String>,
    limit: Option<std::num::NonZeroU32>,
) -> CliResult<u8> {
    let mut request = api.requests.runs_list();
    if let Some(cursor) = cursor {
        request = request.cursor(cursor);
    }
    if let Some(limit) = limit {
        request = request.limit(limit);
    }
    let page = match request.send().await {
        Ok(page) => page.into_inner(),
        Err(e) => return Err(api.error(e).await),
    };
    if out.json() {
        out.json_line(&to_value(&page))?;
        return Ok(0);
    }
    let width = page
        .items
        .iter()
        .map(|r| r.id.len())
        .chain([2])
        .max()
        .unwrap_or(2);
    let mut table = format!("{:<width$}  {:<9}  CREATED\n", "ID", "STATE");
    for run in &page.items {
        table.push_str(&format!(
            "{:<width$}  {:<9}  {}\n",
            run.id,
            run.state.to_string(),
            run.created_at
                .to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
        ));
    }
    out.text(&table)?;
    if let Some(next) = page.next_cursor {
        out.status(&format!("More runs: cli list --cursor {next}"));
    }
    Ok(0)
}

/// `stop <id>`: stop the run and print its final state. If the run already ended (`completed`
/// or `failed`), stderr says so in both output formats; stdout and the exit code do not change.
async fn stop(api: &Api, out: &mut Printer, id: &str) -> CliResult<u8> {
    let run = match api.requests.runs_stop().id(id).send().await {
        Ok(run) => run.into_inner(),
        Err(e) => return Err(api.error(e).await),
    };
    if out.json() {
        out.json_line(&to_value(&run))?;
    } else {
        out.text(&format!("{}\n", run.state))?;
        if let Some(reason) = &run.failure_reason {
            out.status(&format!("failure reason: {reason}"));
        }
    }
    // A completed or failed run ended before the stop (US2/AC2): the same text as the UI.
    if matches!(run.state, RunState::Completed | RunState::Failed) {
        out.status(ALREADY_ENDED);
    }
    Ok(exit_code(run.state))
}

/// `get <id>`: the state of the run and its output so far.
async fn get(api: &Api, out: &mut Printer, id: &str) -> CliResult<u8> {
    let run: Run = match api.requests.runs_get().id(id).send().await {
        Ok(run) => run.into_inner(),
        Err(e) => return Err(api.error(e).await),
    };
    let page = match api.requests.runs_output().id(id).send().await {
        Ok(page) => page.into_inner(),
        Err(e) => return Err(api.error(e).await),
    };
    let output: String = page.items.iter().map(|c| c.text.as_str()).collect();
    if out.json() {
        let mut value = to_value(&run);
        value["output"] = json!(output);
        out.json_line(&value)?;
        return Ok(exit_code(run.state));
    }
    let secs = chrono::SecondsFormat::Secs;
    let mut text = format!("id: {}\nstate: {}\n", run.id, run.state);
    if let Some(reason) = &run.failure_reason {
        text.push_str(&format!("failure reason: {reason}\n"));
    }
    text.push_str(&format!(
        "created: {}\n",
        run.created_at.to_rfc3339_opts(secs, true)
    ));
    if let Some(ended) = run.ended_at {
        text.push_str(&format!("ended: {}\n", ended.to_rfc3339_opts(secs, true)));
    }
    text.push_str(&format!("prompt: {}\n", run.prompt));
    if !output.is_empty() {
        text.push('\n');
        text.push_str(&output);
        if !output.ends_with('\n') {
            text.push('\n');
        }
    }
    out.text(&text)?;
    Ok(exit_code(run.state))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::{Client, types::StartRun};
    use httpmock::prelude::*;

    #[tokio::test]
    async fn start_posts_prompt_to_v1_runs() {
        let server = MockServer::start();
        let mock = server.mock(|when, then| {
            when.method(POST)
                .path("/v1/runs")
                .json_body(serde_json::json!({ "prompt": "hi" }));
            then.status(201)
                .header("content-type", "application/json")
                .json_body(serde_json::json!({
                    "id": "r1", "prompt": "hi", "state": "running",
                    "createdAt": "2026-01-01T00:00:00Z"
                }));
        });

        let client = Client::new(&server.base_url()).expect("build client");
        let run = client
            .runs_start()
            .body(StartRun {
                prompt: "hi".try_into().expect("valid prompt"),
            })
            .send()
            .await
            .expect("start run");

        mock.assert();
        assert_eq!(run.id, "r1");
    }

    #[test]
    fn exit_codes_follow_the_contract() {
        assert_eq!(exit_code(RunState::Completed), 0);
        assert_eq!(exit_code(RunState::Running), 0);
        assert_eq!(exit_code(RunState::Stopped), 2);
        assert_eq!(exit_code(RunState::Failed), 3);
    }

    #[test]
    fn the_api_url_is_required_and_must_be_http() {
        assert!(Api::from_config(None).is_err());
        assert!(Api::from_config(Some("  ")).is_err());
        assert!(Api::from_config(Some("ftp://x")).is_err());
        assert!(Api::from_config(Some("not a url")).is_err());
        let api = Api::from_config(Some("http://localhost:8080/")).expect("valid url");
        assert_eq!(api.url, "http://localhost:8080");
    }
}
