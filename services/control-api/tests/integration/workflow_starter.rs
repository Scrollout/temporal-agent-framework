//! Integration test of `TemporalStarter` (T055) against the Temporal CLI dev server.
//!
//! Source: specs/001-tracer-bullet/contracts/internal-contracts.md §1: task queue
//! `<prefix>.runs`, workflow type `agent-runtime.RunWorkflow`, workflow ID `run-<run id>`,
//! input `{ runId, ownerId, prompt }`.
//!
//! No worker polls the queue: the test checks the started execution, not its result.
//!
//! Setup: `CONTROL_API_TEST_TEMPORAL` MUST name the Temporal CLI executable (a path), or be
//! `download` to let the SDK download and cache the default CLI version. No default: if the
//! variable is unset the test fails with a message (no silent skip). `task test` sets it.

use std::time::Duration;

use base64::Engine;
use control_api::temporal::TemporalStarter;
use control_api::{RunWorkflowInput, WorkflowStarter};
use temporalio_client::{UntypedWorkflow, WorkflowDescribeOptions, WorkflowFetchHistoryOptions};
use temporalio_sdk::testing::{
    EphemeralExe, EphemeralExeVersion, LocalWorkflowEnvironmentOptions, WorkflowEnvironment,
};

const ENV_VAR: &str = "CONTROL_API_TEST_TEMPORAL";
const PREFIX: &str = "agent-runtime-test";
const RUN_ID: &str = "0193a5b2-7c00-7000-8000-000000000001";

fn server_executable() -> EphemeralExe {
    let value = std::env::var(ENV_VAR).unwrap_or_else(|_| {
        panic!(
            "{ENV_VAR} is not set: set it to the path of the Temporal CLI executable, or to \
             `download` to let the SDK download the default CLI"
        )
    });
    if value == "download" {
        EphemeralExe::CachedDownload {
            version: EphemeralExeVersion::Default,
            dest_dir: None,
            ttl: None,
        }
    } else {
        EphemeralExe::ExistingPath(value)
    }
}

/// The JSON input of the first history event (`WorkflowExecutionStarted`).
async fn started_input(client: &temporalio_client::Client, workflow_id: &str) -> serde_json::Value {
    let history = client
        .get_workflow_handle::<UntypedWorkflow>(workflow_id)
        .fetch_history(WorkflowFetchHistoryOptions::default())
        .to_json()
        .await
        .expect("fetch history");
    let history: serde_json::Value = serde_json::from_slice(&history).expect("history JSON");
    let data = history["events"][0]["attributes"]["WorkflowExecutionStartedEventAttributes"]
        ["input"]["payloads"][0]["data"]
        .as_str()
        .expect("input payload of the start event");
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .expect("base64 payload");
    serde_json::from_slice(&bytes).expect("JSON payload")
}

#[tokio::test]
async fn starts_run_workflow_per_contract_and_a_second_start_is_a_success() {
    let env = WorkflowEnvironment::start_local(
        LocalWorkflowEnvironmentOptions::builder()
            .server_executable(server_executable())
            .startup_timeout(Duration::from_secs(30))
            .build(),
    )
    .await
    .expect("start the Temporal dev server");
    let client = env.client().clone();
    let starter = TemporalStarter::new(client.clone(), PREFIX);
    let input = RunWorkflowInput {
        run_id: RUN_ID.to_owned(),
        owner_id: "owner-a".to_owned(),
        prompt: "say hello".to_owned(),
    };

    starter
        .start_run(input.clone())
        .await
        .expect("first start succeeds");

    let workflow_id = format!("run-{RUN_ID}");
    let described = client
        .get_workflow_handle::<UntypedWorkflow>(workflow_id.as_str())
        .describe(WorkflowDescribeOptions::default())
        .await
        .expect("describe the started workflow");
    assert_eq!(described.id(), workflow_id);
    assert_eq!(described.workflow_type(), "agent-runtime.RunWorkflow");
    assert_eq!(described.task_queue(), "agent-runtime-test.runs");
    let first_run = described.run_id().to_owned();

    assert_eq!(
        started_input(&client, &workflow_id).await,
        serde_json::json!({"runId": RUN_ID, "ownerId": "owner-a", "prompt": "say hello"})
    );

    starter
        .start_run(input)
        .await
        .expect("a second start of the same run is a success");
    let again = client
        .get_workflow_handle::<UntypedWorkflow>(workflow_id.as_str())
        .describe(WorkflowDescribeOptions::default())
        .await
        .expect("describe again");
    assert_eq!(
        again.run_id(),
        first_run,
        "the second start must not create a new execution"
    );
}
