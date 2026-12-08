//! Telemetry library: configuration, redacting logs, OpenTelemetry export.
//!
//! - [`Config`] reads settings from environment variables. No default hosts or names.
//! - [`redact`] and [`redacting_layer`] keep secrets out of logs.
//! - [`RedactingExporter`] keeps secrets out of exported spans.
//! - [`run_span`] correlates every log line and span with a run ID.
//! - [`init`] installs all of it and returns a [`Guard`].

use std::borrow::Cow;
use std::time::Duration;

use opentelemetry::trace::TracerProvider as _;
use opentelemetry::{Array, KeyValue, StringValue, Value};
use opentelemetry_otlp::WithExportConfig as _;
use opentelemetry_sdk::Resource;
use opentelemetry_sdk::error::OTelSdkResult;
use opentelemetry_sdk::trace::{SdkTracerProvider, SpanData, SpanExporter};
use tracing::{Span, Subscriber};
use tracing_subscriber::{
    Layer,
    field::MakeExt as _,
    filter::Targets,
    fmt::{self, MakeWriter, format},
    layer::SubscriberExt as _,
    registry::LookupSpan,
    util::SubscriberInitExt as _,
};

/// Fixed marker that replaces every secret.
pub const REDACTED: &str = "[REDACTED]";

/// Env var: service name. Required. No default.
pub const ENV_SERVICE_NAME: &str = "TELEMETRY_SERVICE_NAME";
/// Env var: OTLP endpoint URL. Required. No default.
pub const ENV_OTLP_ENDPOINT: &str = "TELEMETRY_OTLP_ENDPOINT";
/// Env var: log level. Optional. Default: `info`.
pub const ENV_LOG_LEVEL: &str = "TELEMETRY_LOG_LEVEL";
/// Default log level. The only default; hosts and names have none.
pub const DEFAULT_LOG_LEVEL: &str = "info";

/// Prefix of run tokens: `rtk_<base64url>`.
pub const RUN_TOKEN_PREFIX: &str = "rtk_";

/// Time limit for one OTLP export request.
const EXPORT_TIMEOUT: Duration = Duration::from_secs(5);
/// Time limit for the final flush when the [`Guard`] drops.
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(5);

// ---------------------------------------------------------------- config

/// Configuration error. Names variables only; never holds values.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    /// Required variables are unset or empty. Lists every missing name.
    #[error("missing required environment variables: {}", .0.join(", "))]
    Missing(Vec<String>),
}

/// Telemetry settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub service_name: String,
    /// Base URL of the OTLP/HTTP collector, e.g. `http://collector:4318`.
    /// `/v1/traces` is appended.
    pub otlp_endpoint: String,
    /// Log filter: a level (`info`) or directives (`info,hyper=warn`).
    pub log_level: String,
}

impl Config {
    /// Load from the process environment.
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|k| std::env::var(k).ok())
    }

    /// Load from any lookup function. Unset, empty, or blank values count as missing.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let get = |name: &str| lookup(name).filter(|v| !v.trim().is_empty());
        let service_name = get(ENV_SERVICE_NAME);
        let otlp_endpoint = get(ENV_OTLP_ENDPOINT);
        match (service_name, otlp_endpoint) {
            (Some(service_name), Some(otlp_endpoint)) => Ok(Self {
                service_name: service_name.trim().to_owned(),
                otlp_endpoint: otlp_endpoint.trim().to_owned(),
                log_level: get(ENV_LOG_LEVEL)
                    .map_or_else(|| DEFAULT_LOG_LEVEL.to_owned(), |v| v.trim().to_owned()),
            }),
            (name, endpoint) => {
                let mut missing = Vec::new();
                if name.is_none() {
                    missing.push(ENV_SERVICE_NAME.to_owned());
                }
                if endpoint.is_none() {
                    missing.push(ENV_OTLP_ENDPOINT.to_owned());
                }
                Err(ConfigError::Missing(missing))
            }
        }
    }
}

// ------------------------------------------------------------- redaction

const SENSITIVE_NAMES: [&str; 7] = [
    "password",
    "secret",
    "token",
    "api_key",
    "apikey",
    "authorization",
    "credential",
];

/// True if a field name marks a secret value (case-insensitive; `-` equals `_`):
/// password, secret, token, api_key, authorization, credential.
pub fn is_sensitive_field(name: &str) -> bool {
    let h = name.as_bytes();
    SENSITIVE_NAMES.iter().any(|needle| {
        let n = needle.as_bytes();
        h.len() >= n.len()
            && h.windows(n.len())
                .any(|w| w.iter().zip(n).all(|(a, b)| norm(*a) == *b))
    })
}

fn norm(b: u8) -> u8 {
    if b == b'-' {
        b'_'
    } else {
        b.to_ascii_lowercase()
    }
}

/// Characters that can occur inside a credential-shaped word.
fn is_word(b: u8) -> bool {
    b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'+' | b'/' | b'=' | b'.')
}

fn is_value_end(b: u8) -> bool {
    b.is_ascii_whitespace() || matches!(b, b'"' | b'\'' | b',' | b';')
}

fn is_uuid(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 36
        && b.iter().enumerate().all(|(i, c)| match i {
            8 | 13 | 18 | 23 => *c == b'-',
            _ => c.is_ascii_hexdigit(),
        })
}

/// Generic secret: 32+ token characters with at least one digit and one letter.
/// The digit rule keeps long identifiers and kebab-case names readable.
fn is_generic_secret(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() >= 32
        && b.iter()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'_' | b'-' | b'+' | b'/' | b'='))
        && b.iter().any(u8::is_ascii_digit)
        && b.iter().any(u8::is_ascii_alphabetic)
        && !is_uuid(s)
}

struct Scanner<'a> {
    src: &'a str,
    out: Option<String>,
    copied: usize,
}

impl<'a> Scanner<'a> {
    fn bytes(&self) -> &'a [u8] {
        self.src.as_bytes()
    }

    /// Replace `start..end` with the marker. Calls MUST come in ascending order.
    fn replace(&mut self, start: usize, end: usize) {
        let out = self
            .out
            .get_or_insert_with(|| String::with_capacity(self.src.len()));
        out.push_str(&self.src[self.copied..start]);
        out.push_str(REDACTED);
        self.copied = end;
    }

    /// Redact a value after `from`: skip blanks, skip an auth scheme word, take up to a delimiter.
    /// Return the index to continue scanning from.
    fn redact_value(&mut self, from: usize, skip_scheme: bool, min_len: usize) -> usize {
        let b = self.bytes();
        let mut vs = from;
        while vs < b.len() && matches!(b[vs], b' ' | b'\t') {
            vs += 1;
        }
        let mut ve = vs;
        while ve < b.len() && !is_value_end(b[ve]) {
            ve += 1;
        }
        if skip_scheme {
            let scheme = &self.src[vs..ve];
            if scheme.eq_ignore_ascii_case("bearer") || scheme.eq_ignore_ascii_case("basic") {
                return self.redact_value(ve, false, min_len);
            }
        }
        if ve - vs >= min_len.max(1) {
            self.replace(vs, ve);
            ve
        } else {
            from
        }
    }

    /// Handle a `"name":"value"` JSON pair that starts at the quote `i`.
    /// Return the index after the redacted value.
    fn json_pair(&mut self, i: usize) -> Option<usize> {
        let b = self.bytes();
        let mut j = i + 1;
        while j < b.len() && j - i <= 64 && !matches!(b[j], b'"' | b'\\') {
            j += 1;
        }
        if j >= b.len() || b[j] != b'"' || !is_sensitive_field(&self.src[i + 1..j]) {
            return None;
        }
        let mut k = j + 1;
        let skip_ws = |mut k: usize| {
            while k < b.len() && b[k].is_ascii_whitespace() {
                k += 1;
            }
            k
        };
        k = skip_ws(k);
        if b.get(k) != Some(&b':') {
            return None;
        }
        k = skip_ws(k + 1);
        if b.get(k) != Some(&b'"') {
            return None;
        }
        let vs = k + 1;
        let mut ve = vs;
        while ve < b.len() && b[ve] != b'"' {
            ve += if b[ve] == b'\\' { 2 } else { 1 };
        }
        if ve >= b.len() {
            return None;
        }
        self.replace(vs, ve);
        Some(ve)
    }

    /// Scan one word (`start..end`). Return the index to continue from.
    fn word(&mut self, start: usize, end: usize) -> usize {
        let w = &self.src[start..end];
        if w.starts_with("sk-ant-")
            || (w.starts_with(RUN_TOKEN_PREFIX) && w.len() > RUN_TOKEN_PREFIX.len())
        {
            self.replace(start, end);
            return end;
        }
        if let Some(eq) = w.find('=') {
            if is_sensitive_field(&w[..eq]) {
                if eq + 1 < w.len() {
                    self.replace(start + eq + 1, end);
                }
                return end;
            }
            return self.word_value(start + eq + 1, end);
        }
        if w.eq_ignore_ascii_case("bearer") && self.bytes().get(end) == Some(&b' ') {
            return self.redact_value(end, false, 8).max(end);
        }
        if self.bytes().get(end) == Some(&b':') && is_sensitive_field(w) {
            return self.redact_value(end + 1, true, 1).max(end);
        }
        self.word_value(start, end)
    }

    /// Generic check on `.`-separated segments of a word part.
    fn word_value(&mut self, start: usize, end: usize) -> usize {
        let mut s = start;
        while s <= end {
            let e = self.src[s..end].find('.').map_or(end, |p| s + p);
            let seg = &self.src[s..e];
            if seg.starts_with("sk-ant-")
                || (seg.starts_with(RUN_TOKEN_PREFIX) && seg.len() > RUN_TOKEN_PREFIX.len())
                || is_generic_secret(seg)
            {
                self.replace(s, e);
            }
            s = e + 1;
        }
        end
    }
}

/// Replace secrets and credential-shaped values in `input` with [`REDACTED`].
/// Return the input unchanged (borrowed) when nothing matches.
///
/// Matches:
/// - `sk-ant-…` API keys and run tokens `rtk_<base64url>`
/// - values of `Authorization:` / `x-api-key:` headers (any casing) and `Bearer <value>`
/// - `name=value`, `name: value`, and JSON `"name":"value"` where the name is sensitive
/// - generic tokens: 32+ characters of `[A-Za-z0-9_\-+/=]` with a digit and a letter
///   (UUIDs excluded)
pub fn redact(input: &str) -> Cow<'_, str> {
    let mut sc = Scanner {
        src: input,
        out: None,
        copied: 0,
    };
    let n = input.len();
    let mut i = 0;
    while i < n {
        let b = input.as_bytes()[i];
        if b == b'"' {
            i = sc.json_pair(i).unwrap_or(i + 1);
        } else if is_word(b) {
            let start = i;
            while i < n && is_word(input.as_bytes()[i]) {
                i += 1;
            }
            i = sc.word(start, i).max(i);
        } else {
            i += 1;
        }
    }
    match sc.out {
        None => Cow::Borrowed(input),
        Some(mut out) => {
            out.push_str(&input[sc.copied..]);
            Cow::Owned(out)
        }
    }
}

// --------------------------------------------------------------- logging

/// Span that carries `run_id` on every event emitted inside it.
pub fn run_span(run_id: &str) -> Span {
    tracing::info_span!("run", run_id = %run_id)
}

/// Text log layer. Redacts messages and field values; prints span fields
/// (e.g. `run_id=<id>`) as `key=value`. Fields with sensitive names print fully masked.
pub fn redacting_layer<S, W>(writer: W) -> impl Layer<S> + Send + Sync + 'static
where
    S: Subscriber + for<'a> LookupSpan<'a>,
    W: for<'w> MakeWriter<'w> + Send + Sync + 'static,
{
    let fields = format::debug_fn(|w, field, value| {
        let name = field.name();
        if is_sensitive_field(name) {
            return write!(w, "{name}={REDACTED}");
        }
        let text = format!("{value:?}");
        let text = redact(&text);
        if name == "message" {
            w.write_str(&text)
        } else {
            write!(w, "{name}={text}")
        }
    })
    .delimited(" ");
    fmt::layer()
        .with_ansi(false)
        .with_writer(writer)
        .fmt_fields(fields)
}

// ---------------------------------------------------------- OpenTelemetry

fn redact_value(v: &mut Value) {
    match v {
        Value::String(s) => {
            if let Cow::Owned(r) = redact(s.as_str()) {
                *s = StringValue::from(r);
            }
        }
        Value::Array(Array::String(items)) => {
            for s in items {
                if let Cow::Owned(r) = redact(s.as_str()) {
                    *s = StringValue::from(r);
                }
            }
        }
        _ => {}
    }
}

fn redact_attributes(attrs: &mut [KeyValue]) {
    for kv in attrs {
        if is_sensitive_field(kv.key.as_str()) {
            kv.value = Value::String(StringValue::from(REDACTED));
        } else {
            redact_value(&mut kv.value);
        }
    }
}

fn redact_text(s: &mut Cow<'static, str>) {
    if let Cow::Owned(r) = redact(s) {
        *s = Cow::Owned(r);
    }
}

/// Redact span name, attributes, event names, event attributes, and error status text.
pub fn redact_span_data(span: &mut SpanData) {
    redact_text(&mut span.name);
    redact_attributes(&mut span.attributes);
    for event in &mut span.events.events {
        redact_text(&mut event.name);
        redact_attributes(&mut event.attributes);
    }
    if let opentelemetry::trace::Status::Error { description } = &mut span.status {
        redact_text(description);
    }
}

/// Exporter wrapper. Redacts every span before it reaches the inner exporter,
/// so no secret leaves the process.
#[derive(Debug)]
pub struct RedactingExporter<E>(E);

impl<E> RedactingExporter<E> {
    pub fn new(inner: E) -> Self {
        Self(inner)
    }
}

impl<E: SpanExporter> SpanExporter for RedactingExporter<E> {
    fn export(
        &self,
        mut batch: Vec<SpanData>,
    ) -> impl std::future::Future<Output = OTelSdkResult> + Send {
        batch.iter_mut().for_each(redact_span_data);
        self.0.export(batch)
    }

    fn shutdown_with_timeout(&self, timeout: Duration) -> OTelSdkResult {
        self.0.shutdown_with_timeout(timeout)
    }

    fn force_flush(&self) -> OTelSdkResult {
        self.0.force_flush()
    }

    fn set_resource(&mut self, resource: &Resource) {
        self.0.set_resource(resource);
    }
}

/// Error from [`init`]. Messages never hold config values.
#[derive(Debug, thiserror::Error)]
pub enum InitError {
    #[error("invalid {ENV_LOG_LEVEL}: not a level or filter directive list")]
    LogLevel,
    #[error("cannot build OTLP exporter: {0}")]
    Exporter(String),
    #[error("a global subscriber is already installed")]
    AlreadyInitialized,
}

/// Flushes and shuts down OpenTelemetry export on drop. Keep it alive in `main`.
#[must_use = "dropping the guard stops telemetry export"]
pub struct Guard {
    provider: SdkTracerProvider,
}

impl Drop for Guard {
    fn drop(&mut self) {
        // Export errors at exit have no handler; tracing is shutting down.
        let _ = self.provider.shutdown_with_timeout(SHUTDOWN_TIMEOUT);
    }
}

/// Install the global subscriber: log filter, redacting stdout layer, and an
/// OTLP/HTTP trace exporter (redacted) with `service.name` set.
///
/// Export is batched on a background thread. An unreachable endpoint does not
/// fail or block `init`.
pub fn init(config: &Config) -> Result<Guard, InitError> {
    let filter: Targets = config.log_level.parse().map_err(|_| InitError::LogLevel)?;

    let endpoint = format!("{}/v1/traces", config.otlp_endpoint.trim_end_matches('/'));
    let exporter = opentelemetry_otlp::SpanExporter::builder()
        .with_http()
        .with_endpoint(endpoint)
        .with_timeout(EXPORT_TIMEOUT)
        .build()
        .map_err(|e| InitError::Exporter(redact(&e.to_string()).into_owned()))?;

    let provider = SdkTracerProvider::builder()
        .with_resource(
            Resource::builder_empty()
                .with_service_name(config.service_name.clone())
                .build(),
        )
        .with_batch_exporter(RedactingExporter::new(exporter))
        .build();
    let tracer = provider.tracer("telemetry");

    tracing_subscriber::registry()
        .with(filter)
        .with(redacting_layer(std::io::stdout))
        .with(tracing_opentelemetry::layer().with_tracer(tracer))
        .try_init()
        .map_err(|_| InitError::AlreadyInitialized)?;

    Ok(Guard { provider })
}
