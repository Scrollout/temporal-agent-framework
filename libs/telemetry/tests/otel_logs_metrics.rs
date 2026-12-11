//! T098: exported log records and metric attributes never carry secrets.
//! Uses in-memory exporters.

use opentelemetry::logs::{AnyValue, LoggerProvider as _};
use opentelemetry::{KeyValue, Value};
use opentelemetry_appender_tracing::layer::OpenTelemetryTracingBridge;
use opentelemetry_sdk::logs::{InMemoryLogExporter, SdkLoggerProvider};
use opentelemetry_sdk::metrics::data::{AggregatedMetrics, MetricData};
use opentelemetry_sdk::metrics::{InMemoryMetricExporter, PeriodicReader, SdkMeterProvider};
use telemetry::{REDACTED, RedactingLoggerProvider, RedactingMeter, meter, run_span};
use tracing_subscriber::{Registry, layer::SubscriberExt};

const API_KEY: &str = "sk-ant-api03-Zx9QmT4vLp2WnR7sK8dHc3YbF6gJ1aE5uO0iV";
const RUN_TOKEN: &str = "rtk_Qw3Er7Ty1Ui9Op5As2Df8Gh4Jk6Lz0Xc";
const RUN_ID: &str = "4f0c2d6e-8a1b-4c3d-9e5f-7a6b5c4d3e2f";

fn any_string(v: &AnyValue) -> String {
    match v {
        AnyValue::String(s) => s.as_str().to_owned(),
        other => format!("{other:?}"),
    }
}

#[test]
fn exported_logs_drop_secrets_in_body_and_attributes() {
    let mem = InMemoryLogExporter::default();
    let provider = SdkLoggerProvider::builder()
        .with_simple_exporter(mem.clone())
        .build();
    let sub = Registry::default().with(OpenTelemetryTracingBridge::new(
        &RedactingLoggerProvider::new(provider.clone()),
    ));
    tracing::subscriber::with_default(sub, || {
        let span = run_span(RUN_ID);
        let _g = span.enter();
        tracing::info!(
            detail = API_KEY,
            token = RUN_TOKEN,
            api_key = "plainsecretvalue99",
            seq = 7,
            "key is {} and Authorization: Bearer abcdefghijkl",
            API_KEY
        );
    });
    provider.force_flush().unwrap();
    let logs = mem.get_emitted_logs().unwrap();
    assert_eq!(logs.len(), 1);
    let rec = &logs[0].record;

    let dump = format!("{logs:?}");
    for secret in [API_KEY, RUN_TOKEN, "plainsecretvalue99", "abcdefghijkl"] {
        assert!(!dump.contains(secret), "leaked {secret}");
        assert!(!dump.contains(&secret[..8]), "prefix of {secret} leaked");
    }

    let body = any_string(rec.body().unwrap());
    assert!(body.starts_with("key is [REDACTED] and"), "body: {body}");
    let attr = |k: &str| {
        rec.attributes_iter()
            .find(|(key, _)| key.as_str() == k)
            .map(|(_, v)| v.clone())
    };
    assert_eq!(any_string(&attr("detail").unwrap()), REDACTED);
    assert_eq!(any_string(&attr("token").unwrap()), REDACTED);
    assert_eq!(any_string(&attr("api_key").unwrap()), REDACTED);
    assert_eq!(attr("seq"), Some(AnyValue::Int(7)));
}

#[test]
fn log_record_redacts_nested_values() {
    use opentelemetry::logs::{LogRecord as _, Logger as _};
    let mem = InMemoryLogExporter::default();
    let provider = SdkLoggerProvider::builder()
        .with_simple_exporter(mem.clone())
        .build();
    let logger = RedactingLoggerProvider::new(provider.clone()).logger("t");
    let mut rec = logger.create_log_record();
    rec.set_body(AnyValue::from(format!("v={RUN_TOKEN}")));
    rec.add_attribute(
        "list",
        AnyValue::ListAny(Box::new(vec![AnyValue::from(API_KEY.to_owned())])),
    );
    rec.add_attribute(
        "map",
        AnyValue::Map(Box::new(
            [
                ("password".into(), AnyValue::from("hunter2".to_owned())),
                ("note".into(), AnyValue::from(RUN_TOKEN.to_owned())),
            ]
            .into_iter()
            .collect(),
        )),
    );
    rec.add_attribute(
        "raw",
        AnyValue::Bytes(Box::new(API_KEY.as_bytes().to_vec())),
    );
    logger.emit(rec);
    let logs = mem.get_emitted_logs().unwrap();
    let dump = format!("{logs:?}");
    for secret in [API_KEY, RUN_TOKEN, "hunter2"] {
        assert!(!dump.contains(secret), "leaked {secret}");
    }
    assert!(dump.contains(REDACTED));
    // Debug prints bytes as numbers, so the dump cannot show a leak in `raw`: check its text.
    let raw = logs[0]
        .record
        .attributes_iter()
        .find(|(k, _)| k.as_str() == "raw")
        .map(|(_, v)| v.clone());
    match raw {
        Some(AnyValue::Bytes(b)) => {
            let text = String::from_utf8_lossy(&b);
            assert!(!text.contains(API_KEY), "leaked in bytes: {text}");
        }
        other => panic!("raw attribute missing or changed type: {other:?}"),
    }
}

fn collected_attrs(exporter: &InMemoryMetricExporter) -> Vec<KeyValue> {
    let mut out = Vec::new();
    for rm in exporter.get_finished_metrics().unwrap() {
        for sm in rm.scope_metrics() {
            for m in sm.metrics() {
                match m.data() {
                    AggregatedMetrics::U64(MetricData::Sum(s)) => {
                        for dp in s.data_points() {
                            out.extend(dp.attributes().cloned());
                        }
                    }
                    AggregatedMetrics::F64(MetricData::Histogram(h)) => {
                        for dp in h.data_points() {
                            out.extend(dp.attributes().cloned());
                        }
                    }
                    AggregatedMetrics::F64(MetricData::Gauge(g)) => {
                        for dp in g.data_points() {
                            out.extend(dp.attributes().cloned());
                        }
                    }
                    AggregatedMetrics::I64(MetricData::Sum(s)) => {
                        for dp in s.data_points() {
                            out.extend(dp.attributes().cloned());
                        }
                    }
                    other => panic!("unexpected metric data: {other:?}"),
                }
            }
        }
    }
    out
}

#[test]
fn exported_metric_attributes_drop_secrets() {
    let mem = InMemoryMetricExporter::default();
    let provider = SdkMeterProvider::builder()
        .with_reader(PeriodicReader::builder(mem.clone()).build())
        .build();
    let m = RedactingMeter::new(opentelemetry::metrics::MeterProvider::meter(&provider, "t"));
    let attrs = [
        KeyValue::new("run_id", RUN_ID),
        KeyValue::new("note", API_KEY),
        KeyValue::new("detail", format!("t={RUN_TOKEN}")),
        KeyValue::new("token", "plainsecretvalue99"),
        KeyValue::new("seq", 7_i64),
    ];
    m.counter("c").add(1, &attrs);
    m.histogram("h").record(1.5, &attrs);
    m.gauge("g").record(2.5, &attrs);
    m.up_down_counter("u").add(-1, &attrs);
    provider.force_flush().unwrap();

    let got = collected_attrs(&mem);
    assert!(!got.is_empty());
    let dump = format!("{:?}", mem.get_finished_metrics().unwrap());
    for secret in [API_KEY, RUN_TOKEN, "plainsecretvalue99"] {
        assert!(!dump.contains(secret), "leaked {secret}");
        assert!(!dump.contains(&secret[..8]), "prefix of {secret} leaked");
    }
    let find = |k: &str| got.iter().find(|kv| kv.key.as_str() == k).unwrap();
    assert_eq!(find("run_id").value, Value::from(RUN_ID));
    assert_eq!(find("note").value, Value::from(REDACTED));
    assert_eq!(find("token").value, Value::from(REDACTED));
    assert_eq!(find("seq").value, Value::I64(7));
}

#[test]
fn meter_before_init_is_a_noop() {
    // No provider installed in this process: recording must not panic.
    meter("t")
        .counter("c")
        .add(1, &[KeyValue::new("token", RUN_TOKEN)]);
}
