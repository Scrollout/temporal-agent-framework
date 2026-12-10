//! Options of the agent-runtime worker (T043, T154). `cmd/worker/main.rs` and the worker tests
//! use them.
//!
//! Shutdown (T154): after a shutdown starts (SIGTERM), the worker stops polling and waits for
//! running activities at most `shutdown_grace`. Then the SDK cancels each one with the reason
//! "worker shutdown". `executeInSandbox` ends as on every cancel: it stops forwarding and keeps
//! the pod (T153). The SDK reports a cancel for a worker shutdown as a retryable failure (type
//! `WorkerShutdown`) with the last heartbeat details. The server starts the retry at once, and
//! the retry reattaches from `lastSeq`. Without the grace period the worker waits for each run.
use std::time::Duration;

use temporalio_sdk::WorkerOptions;

use crate::activities::{HEARTBEAT_THROTTLE_INTERVAL, RunActivities};
use crate::workflows::run::RunWorkflow;

/// Worker options: `RunWorkflow`, its activities, the heartbeat throttle, and the shutdown grace
/// period.
pub fn options(
    task_queue: &str,
    activities: RunActivities,
    shutdown_grace: Duration,
) -> Result<WorkerOptions, String> {
    Ok(WorkerOptions::new(task_queue)
        .register_workflow::<RunWorkflow>()
        .map_err(|e| format!("cannot register the workflow: {e}"))?
        .register_activities(activities)
        .max_heartbeat_throttle_interval(HEARTBEAT_THROTTLE_INTERVAL)
        .graceful_shutdown_period(shutdown_grace)
        .build())
}

/// Result of one namespace check at start (T208).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NamespaceCheck {
    /// The namespace exists.
    Exists,
    /// Temporal answers that the namespace does not exist.
    Missing,
    /// Temporal could not answer, e.g. it is not reachable.
    Unavailable(String),
}

/// Waits until the Temporal namespace exists (T208): calls `check` at most `attempts` times,
/// `delay` apart. Without this check a worker that starts before the namespace exists stops
/// polling, and runs never start. An error makes the process exit 1, so the kubelet restarts it.
pub async fn wait_for_namespace<F, Fut>(
    namespace: &str,
    mut check: F,
    attempts: u32,
    delay: Duration,
) -> Result<(), String>
where
    F: FnMut() -> Fut,
    Fut: std::future::Future<Output = NamespaceCheck>,
{
    let mut last = NamespaceCheck::Missing;
    for attempt in 1..=attempts {
        last = check().await;
        if last == NamespaceCheck::Exists {
            return Ok(());
        }
        eprintln!("Temporal namespace check {attempt}/{attempts} for {namespace:?}: {last:?}");
        if attempt < attempts {
            tokio::time::sleep(delay).await;
        }
    }
    Err(match last {
        NamespaceCheck::Unavailable(reason) => {
            format!("cannot check the Temporal namespace {namespace:?}: {reason}")
        }
        _ => format!("the Temporal namespace {namespace:?} does not exist"),
    })
}

/// Exit result of the worker (T208): the worker may end only after a shutdown signal. If it
/// ends on its own, even without an error, the process must exit 1 so the kubelet restarts it.
pub fn run_outcome<E: std::fmt::Display>(
    result: Result<(), E>,
    signalled: bool,
) -> Result<(), String> {
    match (result, signalled) {
        (Ok(()), true) => Ok(()),
        (Err(e), true) => Err(format!("worker failed: {e}")),
        (Ok(()), false) => Err("worker stopped without a shutdown signal".to_owned()),
        (Err(e), false) => Err(format!("worker stopped without a shutdown signal: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use std::cell::Cell;

    use super::*;

    #[test]
    fn a_worker_that_ends_after_a_signal_is_a_clean_shutdown() {
        assert_eq!(run_outcome::<String>(Ok(()), true), Ok(()));
    }

    #[test]
    fn a_worker_failure_after_a_signal_is_an_error() {
        assert_eq!(
            run_outcome(Err("boom"), true),
            Err("worker failed: boom".to_owned())
        );
    }

    #[test]
    fn a_worker_that_ends_on_its_own_is_an_error_even_without_a_failure() {
        assert!(run_outcome::<String>(Ok(()), false).is_err());
        let error = run_outcome(Err("namespace not found"), false).unwrap_err();
        assert!(error.contains("without a shutdown signal"), "{error}");
        assert!(error.contains("namespace not found"), "{error}");
    }

    #[tokio::test]
    async fn waits_until_the_namespace_exists() {
        let calls = Cell::new(0);
        let result = wait_for_namespace(
            "default",
            || {
                calls.set(calls.get() + 1);
                let answer = if calls.get() < 3 {
                    NamespaceCheck::Missing
                } else {
                    NamespaceCheck::Exists
                };
                async move { answer }
            },
            5,
            Duration::from_millis(1),
        )
        .await;
        assert_eq!(result, Ok(()));
        assert_eq!(calls.get(), 3);
    }

    #[tokio::test]
    async fn fails_after_the_last_attempt_if_the_namespace_is_missing() {
        let calls = Cell::new(0);
        let result = wait_for_namespace(
            "default",
            || {
                calls.set(calls.get() + 1);
                async { NamespaceCheck::Missing }
            },
            4,
            Duration::from_millis(1),
        )
        .await;
        assert_eq!(
            result,
            Err("the Temporal namespace \"default\" does not exist".to_owned())
        );
        assert_eq!(calls.get(), 4);
    }

    #[tokio::test]
    async fn names_the_reason_if_temporal_cannot_answer() {
        let result = wait_for_namespace(
            "default",
            || async { NamespaceCheck::Unavailable("connection refused".to_owned()) },
            2,
            Duration::from_millis(1),
        )
        .await;
        let error = result.unwrap_err();
        assert!(error.contains("connection refused"), "{error}");
    }
}
