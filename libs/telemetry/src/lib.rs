//! Telemetry library: configuration, redacting logs, OpenTelemetry export.
//!
//! - [`Config`] reads settings from environment variables. No default hosts or names.
//! - [`redact`] and [`redacting_layer`] keep secrets out of logs.
//! - [`RedactingExporter`] keeps secrets out of exported spans.
//! - [`RedactingLoggerProvider`] keeps secrets out of exported OTLP log records.
//! - [`meter`] returns a [`RedactingMeter`] that keeps secrets out of metric attributes.
//! - [`run_span`] correlates every log line and span with a run ID.
//! - [`init`] installs traces, logs and metrics export and returns a [`Guard`].
// The Kani proofs (src/kani.rs) compare a stub with `core::slice::memchr`. Kani builds with nightly.
#![cfg_attr(kani, feature(slice_internals))]

use std::borrow::Cow;
use std::time::Duration;

use std::sync::OnceLock;

use opentelemetry::logs::{AnyValue, Logger, LoggerProvider, Severity};
use opentelemetry::metrics::{Meter, MeterProvider as _};
use opentelemetry::trace::TracerProvider as _;
use opentelemetry::{Array, InstrumentationScope, Key, KeyValue, StringValue, Value};
use opentelemetry_appender_tracing::layer::OpenTelemetryTracingBridge;
use opentelemetry_otlp::WithExportConfig as _;
use opentelemetry_sdk::Resource;
use opentelemetry_sdk::error::OTelSdkResult;
use opentelemetry_sdk::logs::SdkLoggerProvider;
use opentelemetry_sdk::metrics::{PeriodicReader, SdkMeterProvider};
use opentelemetry_sdk::trace::{SdkTracerProvider, SpanData, SpanExporter};
use tracing::{Span, Subscriber};
use tracing_subscriber::{
    Layer,
    field::MakeExt as _,
    filter::{Targets, filter_fn},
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
    /// `/v1/traces`, `/v1/logs` and `/v1/metrics` are appended.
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

#[cfg(not(kani_mutant = "sensitive-field-case"))]
fn norm(b: u8) -> u8 {
    if b == b'-' {
        b'_'
    } else {
        b.to_ascii_lowercase()
    }
}

/// Kani mutant (spec 002, T035): the name match is case-sensitive.
#[cfg(kani_mutant = "sensitive-field-case")]
fn norm(b: u8) -> u8 {
    if b == b'-' { b'_' } else { b }
}

/// True if `w` starts with the API key prefix `sk-ant-`.
#[cfg(not(kani_mutant = "redact-no-sk-ant"))]
fn is_api_key(w: &str) -> bool {
    w.starts_with("sk-ant-")
}

/// Kani mutant (spec 002, T035): the `sk-ant-` rule is dropped.
#[cfg(kani_mutant = "redact-no-sk-ant")]
fn is_api_key(_: &str) -> bool {
    false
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
        // The name can hold a key or token too, e.g. `"rtk_…_token":"…"` (found by fuzzing).
        let mut w = i + 1;
        while w < j {
            if is_word(b[w]) {
                let ws = w;
                while w < j && is_word(b[w]) {
                    w += 1;
                }
                w = self.word(ws, w).max(w);
            } else {
                w += 1;
            }
        }
        let vs = k + 1;
        let mut ve = vs;
        while ve < b.len() && b[ve] != b'"' {
            ve += if b[ve] == b'\\' { 2 } else { 1 };
        }
        if ve >= b.len() {
            // No closing quote, e.g. a log line cut inside the value: redact to the end.
            self.replace(vs, b.len());
            return Some(b.len());
        }
        self.replace(vs, ve);
        Some(ve)
    }

    /// Scan one word (`start..end`). Return the index to continue from.
    fn word(&mut self, start: usize, end: usize) -> usize {
        let w = &self.src[start..end];
        if is_api_key(w) || (w.starts_with(RUN_TOKEN_PREFIX) && w.len() > RUN_TOKEN_PREFIX.len()) {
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
            let next = self.word_value(start + eq + 1, end);
            // `a=b.api_token: value`: the value part ends in a sensitive name (found by fuzzing).
            if self.bytes().get(end) == Some(&b':') && is_sensitive_field(&w[eq + 1..]) {
                return self.redact_value(end + 1, true, 1).max(end);
            }
            return next;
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
            // A segment can hold more `name=value` pairs, e.g. `a=b.c=rtk_…`: if the whole
            // segment does not match, try the part after each `=` (found by fuzzing).
            let mut v = s;
            loop {
                let seg = &self.src[v..e];
                if is_api_key(seg)
                    || (seg.starts_with(RUN_TOKEN_PREFIX) && seg.len() > RUN_TOKEN_PREFIX.len())
                    || is_generic_secret(seg)
                {
                    self.replace(v, e);
                    break;
                }
                match seg.find('=') {
                    Some(p) => v += p + 1,
                    None => break,
                }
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
/// - `sk-ant-…` API keys and run tokens `rtk_<base64url>`, also glued to a word character before
///   them (e.g. `xsk-ant-…`): the marker and the rest of its word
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
    let out = match sc.out {
        None => Cow::Borrowed(input),
        Some(mut out) => {
            out.push_str(&input[sc.copied..]);
            Cow::Owned(out)
        }
    };
    match hide_glued_markers(&out) {
        Some(hidden) => Cow::Owned(hidden),
        None => out,
    }
}

/// True if a key or a run token starts at byte `i` of the word `w`: `sk-ant-`, or `rtk_` and
/// one more word byte. A bare `rtk_` at the end of a word is no token. A word is ASCII, so each
/// byte index is a `char` boundary.
fn marker_at(w: &str, i: usize) -> bool {
    let rest = &w[i..];
    is_api_key(rest)
        || (rest.starts_with(RUN_TOKEN_PREFIX)
            && rest
                .as_bytes()
                .get(RUN_TOKEN_PREFIX.len())
                .is_some_and(|b| is_word(*b)))
}

/// Second pass of [`redact`]: hide each key or run token that is still in `text`, also one
/// glued to a word character before it (e.g. `xsk-ant-…`, `krtk_…`; found by Kani, spec 002,
/// P-FN-01). The marker and the rest of its word become [`REDACTED`]. Return `None` if
/// nothing matches.
fn hide_glued_markers(text: &str) -> Option<String> {
    let b = text.as_bytes();
    let mut out: Option<String> = None;
    let mut copied = 0;
    let mut i = 0;
    while i < b.len() {
        if !is_word(b[i]) {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && is_word(b[i]) {
            i += 1;
        }
        let word = &text[start..i];
        if let Some(m) = (0..word.len()).find(|&k| marker_at(word, k)) {
            let o = out.get_or_insert_with(|| String::with_capacity(text.len()));
            o.push_str(&text[copied..start + m]);
            o.push_str(REDACTED);
            copied = i;
        }
    }
    out.map(|mut o| {
        o.push_str(&text[copied..]);
        o
    })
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

// ------------------------------------------------------------ OTLP logs

fn redact_any(v: &mut AnyValue) {
    match v {
        AnyValue::String(s) => {
            if let Cow::Owned(r) = redact(s.as_str()) {
                *s = StringValue::from(r);
            }
        }
        AnyValue::Bytes(b) => {
            if let Ok(text) = std::str::from_utf8(b)
                && let Cow::Owned(r) = redact(text)
            {
                **b = r.into_bytes();
            }
        }
        AnyValue::ListAny(items) => items.iter_mut().for_each(redact_any),
        AnyValue::Map(map) => {
            for (k, val) in map.iter_mut() {
                if is_sensitive_field(k.as_str()) {
                    *val = AnyValue::String(StringValue::from(REDACTED));
                } else {
                    redact_any(val);
                }
            }
        }
        _ => {}
    }
}

/// Log record wrapper. Redacts the body and every attribute when it is set,
/// so a secret never enters the SDK record.
#[derive(Debug)]
pub struct RedactingLogRecord<R>(R);

impl<R: opentelemetry::logs::LogRecord> opentelemetry::logs::LogRecord for RedactingLogRecord<R> {
    fn set_event_name(&mut self, name: &'static str) {
        self.0.set_event_name(name);
    }

    fn set_target<T>(&mut self, target: T)
    where
        T: Into<Cow<'static, str>>,
    {
        self.0.set_target(target);
    }

    fn set_timestamp(&mut self, timestamp: std::time::SystemTime) {
        self.0.set_timestamp(timestamp);
    }

    fn set_observed_timestamp(&mut self, timestamp: std::time::SystemTime) {
        self.0.set_observed_timestamp(timestamp);
    }

    fn set_severity_text(&mut self, text: &'static str) {
        self.0.set_severity_text(text);
    }

    fn set_severity_number(&mut self, number: Severity) {
        self.0.set_severity_number(number);
    }

    fn set_body(&mut self, mut body: AnyValue) {
        redact_any(&mut body);
        self.0.set_body(body);
    }

    fn add_attributes<I, K, V>(&mut self, attributes: I)
    where
        I: IntoIterator<Item = (K, V)>,
        K: Into<Key>,
        V: Into<AnyValue>,
    {
        for (k, v) in attributes {
            self.add_attribute(k, v);
        }
    }

    fn add_attribute<K, V>(&mut self, key: K, value: V)
    where
        K: Into<Key>,
        V: Into<AnyValue>,
    {
        let key = key.into();
        let mut value = value.into();
        if is_sensitive_field(key.as_str()) {
            value = AnyValue::String(StringValue::from(REDACTED));
        } else {
            redact_any(&mut value);
        }
        self.0.add_attribute(key, value);
    }

    fn set_trace_context(
        &mut self,
        trace_id: opentelemetry::TraceId,
        span_id: opentelemetry::SpanId,
        trace_flags: Option<opentelemetry::TraceFlags>,
    ) {
        self.0.set_trace_context(trace_id, span_id, trace_flags);
    }
}

/// Logger wrapper. Every record it creates redacts its body and attributes.
#[derive(Debug)]
pub struct RedactingLogger<L>(L);

impl<L: Logger> Logger for RedactingLogger<L> {
    type LogRecord = RedactingLogRecord<L::LogRecord>;

    fn create_log_record(&self) -> Self::LogRecord {
        RedactingLogRecord(self.0.create_log_record())
    }

    fn emit(&self, record: Self::LogRecord) {
        self.0.emit(record.0);
    }

    fn event_enabled(&self, level: Severity, target: &str, name: Option<&str>) -> bool {
        self.0.event_enabled(level, target, name)
    }
}

/// Logger provider wrapper. Use it with `OpenTelemetryTracingBridge` so that
/// no secret reaches the log processors or exporters.
#[derive(Debug, Clone)]
pub struct RedactingLoggerProvider<P>(P);

impl<P> RedactingLoggerProvider<P> {
    pub fn new(inner: P) -> Self {
        Self(inner)
    }
}

impl<P: LoggerProvider> LoggerProvider for RedactingLoggerProvider<P> {
    type Logger = RedactingLogger<P::Logger>;

    fn logger_with_scope(&self, scope: InstrumentationScope) -> Self::Logger {
        RedactingLogger(self.0.logger_with_scope(scope))
    }
}

// ---------------------------------------------------------- OTLP metrics

static METER_PROVIDER: OnceLock<SdkMeterProvider> = OnceLock::new();

fn redacted_attributes(attrs: &[KeyValue]) -> Vec<KeyValue> {
    let mut out = attrs.to_vec();
    redact_attributes(&mut out);
    out
}

macro_rules! redacting_instrument {
    ($(#[$doc:meta])* $name:ident, $inner:ident, $method:ident, $ty:ty) => {
        $(#[$doc])*
        #[derive(Debug, Clone)]
        pub struct $name(opentelemetry::metrics::$inner<$ty>);

        impl $name {
            /// Record a measurement. Attributes are redacted first.
            pub fn $method(&self, value: $ty, attributes: &[KeyValue]) {
                self.0.$method(value, &redacted_attributes(attributes));
            }
        }
    };
}

redacting_instrument!(
    /// Monotonic counter. Attribute values are redacted.
    Counter,
    Counter,
    add,
    u64
);
redacting_instrument!(
    /// Counter that can go up and down. Attribute values are redacted.
    UpDownCounter,
    UpDownCounter,
    add,
    i64
);
redacting_instrument!(
    /// Histogram. Attribute values are redacted.
    Histogram,
    Histogram,
    record,
    f64
);
redacting_instrument!(
    /// Gauge. Attribute values are redacted.
    Gauge,
    Gauge,
    record,
    f64
);

/// Meter whose instruments redact attribute values before they enter the SDK.
/// Get one with [`meter`]. Instruments from any other meter are not redacted:
/// do not build them (the global meter provider is not set).
#[derive(Debug, Clone)]
pub struct RedactingMeter(Meter);

impl RedactingMeter {
    /// Wrap an SDK meter. Use this to test with an in-memory exporter.
    pub fn new(inner: Meter) -> Self {
        Self(inner)
    }

    pub fn counter(&self, name: impl Into<Cow<'static, str>>) -> Counter {
        Counter(self.0.u64_counter(name).build())
    }

    pub fn up_down_counter(&self, name: impl Into<Cow<'static, str>>) -> UpDownCounter {
        UpDownCounter(self.0.i64_up_down_counter(name).build())
    }

    pub fn histogram(&self, name: impl Into<Cow<'static, str>>) -> Histogram {
        Histogram(self.0.f64_histogram(name).build())
    }

    pub fn gauge(&self, name: impl Into<Cow<'static, str>>) -> Gauge {
        Gauge(self.0.f64_gauge(name).build())
    }
}

/// Meter for `name`. Before [`init`] (or if metric export is off) it is a no-op.
pub fn meter(name: &'static str) -> RedactingMeter {
    RedactingMeter(match METER_PROVIDER.get() {
        Some(provider) => provider.meter(name),
        None => opentelemetry::metrics::noop::NoopMeterProvider::new().meter(name),
    })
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

/// Flushes and shuts down trace, log and metric export on drop. Keep it alive in `main`.
#[must_use = "dropping the guard stops telemetry export"]
pub struct Guard {
    tracer: SdkTracerProvider,
    logger: SdkLoggerProvider,
    meter: SdkMeterProvider,
}

impl Drop for Guard {
    fn drop(&mut self) {
        // Export errors at exit have no handler; tracing is shutting down.
        let _ = self.tracer.shutdown_with_timeout(SHUTDOWN_TIMEOUT);
        let _ = self.logger.shutdown_with_timeout(SHUTDOWN_TIMEOUT);
        let _ = self.meter.shutdown_with_timeout(SHUTDOWN_TIMEOUT);
    }
}

/// Targets that must not feed the OTLP log bridge: the export path itself
/// would log into the exporter and loop.
fn is_export_path_target(target: &str) -> bool {
    ["opentelemetry", "reqwest", "hyper", "h2", "tower", "rustls"]
        .iter()
        .any(|p| {
            target == *p
                || target.starts_with(&format!("{p}_"))
                || target.starts_with(&format!("{p}::"))
        })
}

/// Install the global subscriber: log filter, redacting stdout layer, and
/// OTLP/HTTP export of traces, logs and metrics (all redacted) with
/// `service.name` set. Endpoints: `<base>/v1/traces`, `/v1/logs`, `/v1/metrics`.
///
/// Export is batched on background threads. An unreachable endpoint does not
/// fail or block `init`. Metrics export every 60 s and on shutdown.
pub fn init(config: &Config) -> Result<Guard, InitError> {
    let filter: Targets = config.log_level.parse().map_err(|_| InitError::LogLevel)?;

    let base = config.otlp_endpoint.trim_end_matches('/');
    let exporter_err =
        |e: &dyn std::fmt::Display| InitError::Exporter(redact(&e.to_string()).into_owned());
    let resource = || {
        Resource::builder_empty()
            .with_service_name(config.service_name.clone())
            .build()
    };

    let span_exporter = opentelemetry_otlp::SpanExporter::builder()
        .with_http()
        .with_endpoint(format!("{base}/v1/traces"))
        .with_timeout(EXPORT_TIMEOUT)
        .build()
        .map_err(|e| exporter_err(&e))?;
    let log_exporter = opentelemetry_otlp::LogExporter::builder()
        .with_http()
        .with_endpoint(format!("{base}/v1/logs"))
        .with_timeout(EXPORT_TIMEOUT)
        .build()
        .map_err(|e| exporter_err(&e))?;
    let metric_exporter = opentelemetry_otlp::MetricExporter::builder()
        .with_http()
        .with_endpoint(format!("{base}/v1/metrics"))
        .with_timeout(EXPORT_TIMEOUT)
        .build()
        .map_err(|e| exporter_err(&e))?;

    let tracer_provider = SdkTracerProvider::builder()
        .with_resource(resource())
        .with_batch_exporter(RedactingExporter::new(span_exporter))
        .build();
    let tracer = tracer_provider.tracer("telemetry");
    let logger_provider = SdkLoggerProvider::builder()
        .with_resource(resource())
        .with_batch_exporter(log_exporter)
        .build();
    let meter_provider = SdkMeterProvider::builder()
        .with_resource(resource())
        .with_reader(PeriodicReader::builder(metric_exporter).build())
        .build();

    let log_bridge =
        OpenTelemetryTracingBridge::new(&RedactingLoggerProvider::new(logger_provider.clone()))
            .with_filter(filter_fn(|meta| !is_export_path_target(meta.target())));

    tracing_subscriber::registry()
        .with(filter)
        .with(redacting_layer(std::io::stdout))
        .with(tracing_opentelemetry::layer().with_tracer(tracer))
        .with(log_bridge)
        .try_init()
        .map_err(|_| InitError::AlreadyInitialized)?;

    // First init wins; a second init fails above before it reaches this line.
    let _ = METER_PROVIDER.set(meter_provider.clone());

    Ok(Guard {
        tracer: tracer_provider,
        logger: logger_provider,
        meter: meter_provider,
    })
}

// Kani proofs of `redact` and `is_sensitive_field` (spec 002, P-FN-01, P-FN-04). Only `cargo kani` builds them.
#[cfg(kani)]
#[path = "kani.rs"]
mod proofs;

// Bounded exhaustive test of `redact` (spec 002, P-FN-01, P-FN-04): Kani does not fit its budget.
#[cfg(test)]
#[path = "exhaustive.rs"]
mod exhaustive;

#[cfg(test)]
mod tests {
    use super::is_export_path_target;

    #[test]
    fn export_path_targets_are_the_exporter_crates_and_their_modules() {
        for target in [
            "opentelemetry",
            "opentelemetry_sdk",
            "hyper::client",
            "h2",
            "rustls::conn",
        ] {
            assert!(is_export_path_target(target), "{target}");
        }
        for target in [
            "control_api",
            "control_api::http",
            "hyperlocal",
            "towers",
            "app::reqwest",
        ] {
            assert!(!is_export_path_target(target), "{target}");
        }
    }
}
