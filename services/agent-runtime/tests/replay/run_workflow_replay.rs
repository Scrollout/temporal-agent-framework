//! Replay tests for `agent-runtime.RunWorkflow` (T037).
//!
//! Source: specs/001-tracer-bullet/research.md R1 (Temporal Rust SDK 1.4.0) and R11 (replay
//! tests for workflow changes); contracts/internal-contracts.md section 1 (the run token never
//! enters workflow history). See `tests/replay/README.md` for the rules.
//!
//! Approach: OFFLINE replay. `temporalio_sdk::workflow_replayer::WorkflowReplayer` replays
//! recorded histories against the current `RunWorkflow` code with no Temporal server. Each file
//! `tests/replay/histories/*.json` is one history (Temporal JSON, as exported by
//! `temporal workflow show --output json`). A non-determinism error, a workflow task failure,
//! or a malformed history fails the test and names the file.
//!
//! Empty directory rule (test-first): while `PENDING_T038` is `true`, zero histories pass
//! (the workflow is a stub and has no history to record). T038 records the first histories and
//! MUST set `PENDING_T038` to `false`. After that, zero histories fail the test, and, while the
//! marker is `true`, any history present fails the test ("remove the marker"). So the harness
//! cannot pass as "verified" without at least one history.

use std::{
    fs,
    path::{Path, PathBuf},
};

use agent_runtime::workflows::run::RunWorkflow;
use base64::{Engine, engine::general_purpose::STANDARD};
use temporalio_client::WorkflowHistory;
use temporalio_sdk::workflow_replayer::{WorkflowReplayer, WorkflowReplayerOptions};

/// T038 MUST set this to `false` in the same change that commits the first histories.
const PENDING_T038: bool = false;

/// Strings that MUST NOT appear in a committed history (run token prefix, provider key prefix).
const FORBIDDEN: [&str; 2] = ["rtk_", "sk-ant-"];

fn histories_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/replay/histories")
}

/// All `*.json` files in the directory, sorted by name.
fn history_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = fs::read_dir(dir)
        .unwrap_or_else(|e| panic!("read {}: {e}", dir.display()))
        .map(|entry| entry.expect("dir entry").path())
        .filter(|p| p.extension().is_some_and(|ext| ext == "json"))
        .collect();
    files.sort();
    files
}

/// Naming rule: `<story>-<case>.json`, lowercase, e.g. `us1-happy.json`.
fn valid_name(name: &str) -> bool {
    let Some(stem) = name.strip_suffix(".json") else {
        return false;
    };
    let ok_chars = stem
        .chars()
        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-');
    let story_case = stem.split_once('-');
    ok_chars
        && story_case.is_some_and(|(story, case)| {
            story.starts_with("us") && story.len() > 2 && !case.is_empty()
        })
}

/// Collect every string in the JSON value; payload `data` fields are base64, so decode each
/// string that decodes cleanly to UTF-8 and scan the decoded text too.
fn collect_strings(value: &serde_json::Value, out: &mut Vec<String>) {
    match value {
        serde_json::Value::String(s) => {
            out.push(s.clone());
            if let Ok(bytes) = STANDARD.decode(s)
                && let Ok(text) = String::from_utf8(bytes)
            {
                out.push(text);
            }
        }
        serde_json::Value::Array(items) => items.iter().for_each(|v| collect_strings(v, out)),
        serde_json::Value::Object(map) => map.values().for_each(|v| collect_strings(v, out)),
        _ => {}
    }
}

/// Returns the forbidden strings found in the raw file or in any decoded payload.
fn find_secrets(raw: &[u8]) -> Vec<&'static str> {
    let mut texts = vec![String::from_utf8_lossy(raw).into_owned()];
    if let Ok(value) = serde_json::from_slice::<serde_json::Value>(raw) {
        collect_strings(&value, &mut texts);
    }
    FORBIDDEN
        .into_iter()
        .filter(|needle| texts.iter().any(|t| t.contains(needle)))
        .collect()
}

fn replayer() -> WorkflowReplayer {
    let options = WorkflowReplayerOptions::new()
        .register_workflow::<RunWorkflow>()
        .expect("register RunWorkflow")
        .build();
    WorkflowReplayer::new(options).expect("build the replayer")
}

#[test]
fn history_marker_matches_directory() {
    let files = history_files(&histories_dir());
    if PENDING_T038 {
        assert!(
            files.is_empty(),
            "PENDING_T038 is true but histories exist ({files:?}): set PENDING_T038 to false"
        );
    } else {
        assert!(
            !files.is_empty(),
            "no histories in {}: record at least one (see tests/replay/README.md)",
            histories_dir().display()
        );
    }
}

#[test]
fn histories_follow_naming_and_hold_no_secrets() {
    for path in history_files(&histories_dir()) {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        assert!(
            valid_name(&name),
            "{name}: name MUST be <story>-<case>.json (lowercase), e.g. us1-happy.json"
        );
        let raw = fs::read(&path).unwrap();
        let found = find_secrets(&raw);
        assert!(found.is_empty(), "{name}: history contains {found:?}");
    }
}

#[test]
fn secret_check_detects_plain_and_encoded_values() {
    assert!(find_secrets(br#"{"a":"x rtk_abc"}"#).contains(&"rtk_"));
    let encoded = STANDARD.encode("\"sk-ant-secret\"");
    let json = format!(r#"{{"payloads":[{{"data":"{encoded}"}}]}}"#);
    assert!(find_secrets(json.as_bytes()).contains(&"sk-ant-"));
    assert!(find_secrets(br#"{"a":"clean"}"#).is_empty());
    assert!(valid_name("us1-happy.json"));
    assert!(valid_name("us2-provider-failure.json"));
    assert!(!valid_name("happy.json"));
    assert!(!valid_name("US1-Happy.json"));
}

#[tokio::test]
async fn recorded_histories_replay_without_nondeterminism() {
    let replayer = replayer();
    let files = history_files(&histories_dir());
    let mut failures = Vec::new();
    for path in files {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        let raw = fs::read(&path).unwrap();
        let history = match WorkflowHistory::from_json(&raw) {
            Ok(h) => h,
            Err(e) => {
                failures.push(format!("{name}: not a Temporal JSON history: {e}"));
                continue;
            }
        };
        if let Err(e) = replayer.replay_workflow(history).await {
            failures.push(format!("{name}: {e}"));
        }
    }
    assert!(
        failures.is_empty(),
        "replay failed (never edit a history; add a versioning patch to the workflow):\n{}",
        failures.join("\n")
    );
}
