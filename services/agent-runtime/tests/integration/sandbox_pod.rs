//! Sandbox pod spec tests and RBAC checks (T041).
//!
//! - Pod spec tests: pure, no cluster. They test `build_pod` (T042 implements it; until then they
//!   fail with "T042").
//! - Static RBAC test: parses `deploy/base/rbac.yaml`; runs in CI without a cluster.
//! - Cluster RBAC test: `#[ignore]`, needs `AGENT_RUNTIME_TEST_KUBECONFIG` (no default) pointing
//!   at a cluster where T040 is applied. It only runs `kubectl auth can-i` (read-only). Run it
//!   on purpose: `cargo test --test sandbox_pod -- --ignored`.
use std::collections::BTreeSet;

use agent_runtime::sandbox::pod::{
    PodRequest, RunnerBackend, RunnerLimits, SandboxConfig, build_pod, pod_name,
};
use agent_runtime::workflows::run::EXECUTE_SCHEDULE_TO_CLOSE;
use k8s_openapi::api::core::v1::{Container, EnvVar, Pod, PodSpec};

const DIGEST: &str = "sha256:0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

fn config() -> SandboxConfig {
    SandboxConfig {
        namespace: "agents-sandbox".into(),
        image: format!("registry.example.test/agent-runner@{DIGEST}"),
        // Not the default (kata-qemu-runtime-rs): proves the value is not hard-coded.
        runtime_class: "gvisor-test".into(),
        cpu_request: "150m".into(),
        cpu_limit: "750m".into(),
        memory_request: "192Mi".into(),
        memory_limit: "640Mi".into(),
        ephemeral_storage_limit: "320Mi".into(),
        state_size_limit: "96Mi".into(),
        active_deadline_seconds: 3725,
        anthropic_base_url: "http://credential-broker.agents.svc:8080".into(),
        model: "model-under-test".into(),
        backend: RunnerBackend::AgentSdk,
        run_as_user: 65532,
        probe_egress_url: None,
        // Not the runner defaults (5, 40, 30, 60, 8192): proves the values are not hard-coded.
        runner_limits: RunnerLimits {
            max_requests: Some(4),
            retry_window_seconds: Some(35),
            request_timeout_seconds: Some(25),
            idle_timeout_seconds: Some(55),
            max_answer_tokens: Some(4096),
        },
    }
}

fn request() -> PodRequest {
    PodRequest {
        run_id: "abc-123".into(),
        token_secret_name: "ar-run-abc-123-token".into(),
        prompt: "Explain the borrow checker in two lines.".into(),
    }
}

fn pod() -> Pod {
    build_pod(&config(), &request())
}

fn spec(pod: &Pod) -> &PodSpec {
    pod.spec.as_ref().expect("pod spec")
}

fn container(pod: &Pod) -> &Container {
    let containers = &spec(pod).containers;
    assert_eq!(containers.len(), 1, "exactly one container");
    &containers[0]
}

fn env<'a>(pod: &'a Pod, name: &str) -> &'a EnvVar {
    container(pod)
        .env
        .as_deref()
        .unwrap_or_default()
        .iter()
        .find(|e| e.name == name)
        .unwrap_or_else(|| panic!("env var {name} missing"))
}

fn env_value<'a>(pod: &'a Pod, name: &str) -> &'a str {
    env(pod, name)
        .value
        .as_deref()
        .unwrap_or_else(|| panic!("env var {name} has no literal value"))
}

// ---- identity and placement ----

#[test]
fn pod_name_is_run_dash_run_id() {
    assert_eq!(pod_name("abc-123"), "run-abc-123");
    let pod = pod();
    assert_eq!(pod.metadata.name.as_deref(), Some("run-abc-123"));
}

#[test]
fn namespace_comes_from_config() {
    let mut cfg = config();
    cfg.namespace = "other-sandbox".into();
    let pod = build_pod(&cfg, &request());
    assert_eq!(pod.metadata.namespace.as_deref(), Some("other-sandbox"));
}

#[test]
fn labels_hold_the_broker_egress_label_and_run_id() {
    let pod = pod();
    let labels = pod.metadata.labels.expect("labels");
    // network-policies.yaml: policies `sandbox-egress`, `sandbox-dns`, and the broker ingress
    // select pods by `sandbox: "true"`.
    assert_eq!(labels.get("sandbox").map(String::as_str), Some("true"));
    assert_eq!(labels.get("run-id").map(String::as_str), Some("abc-123"));
    assert_eq!(
        labels
            .get("app.kubernetes.io/managed-by")
            .map(String::as_str),
        Some("agent-runtime")
    );
}

#[test]
fn runtime_class_comes_from_config() {
    assert_eq!(
        spec(&pod()).runtime_class_name.as_deref(),
        Some("gvisor-test")
    );
}

#[test]
fn resources_come_from_config() {
    let pod = pod();
    let res = container(&pod).resources.as_ref().expect("resources");
    let get = |m: &Option<std::collections::BTreeMap<String, _>>, k: &str| -> String {
        let q: &k8s_openapi::apimachinery::pkg::api::resource::Quantity = m
            .as_ref()
            .and_then(|m| m.get(k))
            .unwrap_or_else(|| panic!("{k} missing"));
        q.0.clone()
    };
    assert_eq!(get(&res.requests, "cpu"), "150m");
    assert_eq!(get(&res.limits, "cpu"), "750m");
    assert_eq!(get(&res.requests, "memory"), "192Mi");
    assert_eq!(get(&res.limits, "memory"), "640Mi");
}

/// T182 (FR-011, constitution IV): disk is bounded. The container has an `ephemeral-storage`
/// limit and the `/state` emptyDir a `sizeLimit`, both from configuration.
#[test]
fn disk_limits_come_from_config() {
    let pod = pod();
    let res = container(&pod).resources.as_ref().expect("resources");
    let limit = res
        .limits
        .as_ref()
        .and_then(|m| m.get("ephemeral-storage"))
        .expect("ephemeral-storage limit");
    assert_eq!(limit.0, "320Mi");
    let dir = env_value(&pod, "RUNNER_STATE_DIR");
    let mount = container(&pod)
        .volume_mounts
        .as_deref()
        .unwrap_or_default()
        .iter()
        .find(|m| m.mount_path == dir)
        .expect("state mount");
    let volume = spec(&pod)
        .volumes
        .as_deref()
        .unwrap_or_default()
        .iter()
        .find(|v| v.name == mount.name)
        .expect("state volume");
    let empty_dir = volume.empty_dir.as_ref().expect("emptyDir");
    assert_eq!(
        empty_dir.size_limit.as_ref().map(|q| q.0.as_str()),
        Some("96Mi")
    );
    assert_ne!(
        empty_dir.medium.as_deref(),
        Some("Memory"),
        "a tmpfs would count against the memory limit, not the disk limit"
    );
}

#[test]
fn config_rejects_bad_disk_limits() {
    let mut cfg = config();
    cfg.ephemeral_storage_limit = "lots".into();
    cfg.state_size_limit = "0".into();
    let msg = cfg.validate().unwrap_err().to_string();
    assert!(msg.contains("ephemeral_storage_limit"), "{msg}");
    assert!(msg.contains("state_size_limit"), "{msg}");
    assert!(!msg.contains("lots"), "{msg}");
}

/// T181 (SC-008, constitution VI): if `deleteSandboxPod` fails after its retries, the pod still
/// ends. `activeDeadlineSeconds` comes from configuration.
#[test]
fn active_deadline_comes_from_config() {
    assert_eq!(spec(&pod()).active_deadline_seconds, Some(3725));
    let mut cfg = config();
    cfg.active_deadline_seconds = 7200;
    let pod = build_pod(&cfg, &request());
    assert_eq!(spec(&pod).active_deadline_seconds, Some(7200));
}

/// T181: the deadline never cuts a healthy run. It is at least the `executeInSandbox`
/// schedule-to-close bound (the pod starts after the activity was scheduled).
#[test]
fn config_rejects_a_deadline_below_the_execute_bound() {
    let bound = EXECUTE_SCHEDULE_TO_CLOSE.as_secs() as i64;
    let mut cfg = config();
    cfg.active_deadline_seconds = bound;
    assert_eq!(cfg.validate(), Ok(()));
    for bad in [bound - 1, 0, -5] {
        cfg.active_deadline_seconds = bad;
        let msg = cfg.validate().unwrap_err().to_string();
        assert!(msg.contains("active_deadline_seconds"), "{bad}: {msg}");
    }
}

/// Environment of a valid sandbox configuration (names of `internal/sandbox/pod.rs`).
fn base_env() -> std::collections::BTreeMap<&'static str, String> {
    std::collections::BTreeMap::from([
        (
            "AGENT_RUNTIME_SANDBOX_NAMESPACE",
            "agents-sandbox".to_owned(),
        ),
        (
            "AGENT_RUNTIME_SANDBOX_IMAGE",
            format!("registry.example.test/r@{DIGEST}"),
        ),
        ("AGENT_RUNTIME_SANDBOX_RUNTIME_CLASS", "rc".to_owned()),
        ("AGENT_RUNTIME_SANDBOX_CPU_REQUEST", "100m".to_owned()),
        ("AGENT_RUNTIME_SANDBOX_CPU_LIMIT", "1".to_owned()),
        ("AGENT_RUNTIME_SANDBOX_MEMORY_REQUEST", "128Mi".to_owned()),
        ("AGENT_RUNTIME_SANDBOX_MEMORY_LIMIT", "512Mi".to_owned()),
        (
            "AGENT_RUNTIME_SANDBOX_EPHEMERAL_STORAGE_LIMIT",
            "1Gi".to_owned(),
        ),
        ("AGENT_RUNTIME_SANDBOX_STATE_SIZE_LIMIT", "256Mi".to_owned()),
        (
            "AGENT_RUNTIME_SANDBOX_ACTIVE_DEADLINE_SECONDS",
            "3900".to_owned(),
        ),
        (
            "AGENT_RUNTIME_SANDBOX_BROKER_URL",
            "http://b.test:8080".to_owned(),
        ),
        ("AGENT_RUNTIME_RUNNER_MODEL", "m".to_owned()),
        ("AGENT_RUNTIME_RUNNER_BACKEND", "messages_api".to_owned()),
    ])
}

const BOUND_NAMES: [&str; 3] = [
    "AGENT_RUNTIME_SANDBOX_EPHEMERAL_STORAGE_LIMIT",
    "AGENT_RUNTIME_SANDBOX_STATE_SIZE_LIMIT",
    "AGENT_RUNTIME_SANDBOX_ACTIVE_DEADLINE_SECONDS",
];

/// T181, T182: the disk limits and the deadline are required. A sandbox with no bound is never
/// created by default.
#[test]
fn config_reads_the_disk_limits_and_the_deadline_from_the_environment() {
    let env = base_env();
    let cfg = SandboxConfig::from_lookup(|n| env.get(n).cloned()).expect("valid");
    assert_eq!(cfg.ephemeral_storage_limit, "1Gi");
    assert_eq!(cfg.state_size_limit, "256Mi");
    assert_eq!(cfg.active_deadline_seconds, 3900);

    let mut missing = env.clone();
    missing.retain(|k, _| !BOUND_NAMES.contains(k));
    let msg = SandboxConfig::from_lookup(|n| missing.get(n).cloned())
        .unwrap_err()
        .to_string();
    for name in BOUND_NAMES {
        assert!(msg.contains(name), "{name} listed: {msg}");
    }

    for bad in ["abc", "1.5", "-1", "60"] {
        let mut env = env.clone();
        env.insert(
            "AGENT_RUNTIME_SANDBOX_ACTIVE_DEADLINE_SECONDS",
            bad.to_owned(),
        );
        let msg = SandboxConfig::from_lookup(|n| env.get(n).cloned())
            .unwrap_err()
            .to_string();
        assert!(
            msg.contains("active_deadline_seconds") || msg.contains(BOUND_NAMES[2]),
            "{bad}: {msg}"
        );
        assert!(!msg.contains(&format!(" {bad}")), "{bad}: {msg}");
    }
}

/// T181, T182: each overlay (dev, test, prod) sets the disk limits and the deadline, and the
/// values pass the configuration checks.
#[test]
fn every_overlay_sets_valid_disk_limits_and_deadline() {
    for overlay in ["dev", "test", "prod"] {
        let path = format!(
            "{}/deploy/overlays/{overlay}/kustomization.yaml",
            env!("CARGO_MANIFEST_DIR")
        );
        let text = std::fs::read_to_string(&path).expect("overlay");
        let doc: serde_yaml::Value = serde_yaml::from_str(&text).expect("YAML");
        let literals: std::collections::BTreeMap<String, String> = doc["configMapGenerator"]
            .as_sequence()
            .expect("configMapGenerator")
            .iter()
            .flat_map(|g| g["literals"].as_sequence().cloned().unwrap_or_default())
            .filter_map(|l| {
                let (k, v) = l.as_str()?.split_once('=')?;
                Some((k.to_owned(), v.to_owned()))
            })
            .collect();
        let mut env = base_env();
        for name in BOUND_NAMES {
            let value = literals
                .get(name)
                .unwrap_or_else(|| panic!("{overlay}: {name} not set"));
            env.insert(name, value.clone());
        }
        SandboxConfig::from_lookup(|n| env.get(n).cloned())
            .unwrap_or_else(|e| panic!("{overlay}: {e}"));
    }
}

#[test]
fn image_comes_from_config() {
    assert_eq!(
        container(&pod()).image.as_deref(),
        Some(config().image.as_str())
    );
}

#[test]
fn config_rejects_a_tag_only_image() {
    let mut cfg = config();
    cfg.image = "registry.example.test/agent-runner:latest".into();
    assert!(cfg.validate().is_err(), "tag-only image must be rejected");
    cfg.image = "registry.example.test/agent-runner@sha256:abc".into();
    assert!(cfg.validate().is_err(), "short digest must be rejected");
}

#[test]
fn config_accepts_a_digest_pinned_image() {
    assert_eq!(config().validate(), Ok(()));
}

// ---- pod security ----

#[test]
fn pod_level_hardening() {
    let pod = pod();
    let spec = spec(&pod);
    assert_eq!(spec.automount_service_account_token, Some(false));
    assert_eq!(spec.enable_service_links, Some(false));
    assert_eq!(spec.restart_policy.as_deref(), Some("Never"));
    // No sandbox ServiceAccount exists (T040 defines only `agent-runtime`): the pod uses
    // `default` in the sandbox namespace, which has no token mounted. It must never use the
    // agent-runtime ServiceAccount.
    assert!(matches!(
        spec.service_account_name.as_deref(),
        None | Some("default")
    ));
    assert_ne!(spec.host_network, Some(true));
    assert_ne!(spec.host_pid, Some(true));
    assert_ne!(spec.host_ipc, Some(true));
}

#[test]
fn container_security_context() {
    let pod = pod();
    let sc = container(&pod)
        .security_context
        .as_ref()
        .expect("securityContext");
    assert_eq!(sc.run_as_non_root, Some(true));
    assert_eq!(sc.run_as_user, Some(65532));
    assert_eq!(sc.read_only_root_filesystem, Some(true));
    assert_eq!(sc.allow_privilege_escalation, Some(false));
    assert_ne!(sc.privileged, Some(true));
    let caps = sc.capabilities.as_ref().expect("capabilities");
    assert_eq!(caps.drop.as_deref(), Some(&["ALL".to_string()][..]));
    assert!(caps.add.as_deref().unwrap_or_default().is_empty());
    let seccomp = sc.seccomp_profile.as_ref().expect("seccomp");
    assert_eq!(seccomp.type_, "RuntimeDefault");
}

#[test]
fn run_as_user_comes_from_config() {
    let mut cfg = config();
    cfg.run_as_user = 12345;
    let pod = build_pod(&cfg, &request());
    let sc = container(&pod)
        .security_context
        .as_ref()
        .expect("securityContext");
    assert_eq!(sc.run_as_user, Some(12345));
    assert_eq!(sc.run_as_non_root, Some(true));
}

// ---- environment (contract section 4) ----

#[test]
fn api_key_comes_from_the_token_secret_never_a_literal() {
    let pod = pod();
    let var = env(&pod, "ANTHROPIC_API_KEY");
    assert_eq!(var.value, None, "no literal value");
    let sel = var
        .value_from
        .as_ref()
        .and_then(|v| v.secret_key_ref.as_ref())
        .expect("secretKeyRef");
    assert_eq!(sel.name, "ar-run-abc-123-token");
    assert_eq!(sel.key, "token");
    assert_ne!(sel.optional, Some(true));
}

#[test]
fn runner_env_comes_from_config_and_request() {
    let pod = pod();
    assert_eq!(env_value(&pod, "RUN_ID"), "abc-123");
    assert_eq!(
        env_value(&pod, "ANTHROPIC_BASE_URL"),
        "http://credential-broker.agents.svc:8080"
    );
    assert_eq!(env_value(&pod, "RUNNER_MODEL"), "model-under-test");
    assert_eq!(env_value(&pod, "RUNNER_BACKEND"), "agent_sdk");
}

#[test]
fn runner_limits_come_from_config() {
    let pod = pod();
    assert_eq!(env_value(&pod, "RUNNER_MAX_REQUESTS"), "4");
    assert_eq!(env_value(&pod, "RUNNER_RETRY_WINDOW_SECONDS"), "35");
    assert_eq!(env_value(&pod, "RUNNER_REQUEST_TIMEOUT_SECONDS"), "25");
    assert_eq!(env_value(&pod, "RUNNER_IDLE_TIMEOUT_SECONDS"), "55");
    assert_eq!(env_value(&pod, "RUNNER_MAX_ANSWER_TOKENS"), "4096");
}

#[test]
fn unset_runner_limits_leave_the_runner_defaults() {
    let mut cfg = config();
    cfg.runner_limits = RunnerLimits::default();
    let pod = build_pod(&cfg, &request());
    let names: Vec<&str> = container(&pod)
        .env
        .iter()
        .flatten()
        .map(|e| e.name.as_str())
        .collect();
    for name in [
        "RUNNER_MAX_REQUESTS",
        "RUNNER_RETRY_WINDOW_SECONDS",
        "RUNNER_REQUEST_TIMEOUT_SECONDS",
        "RUNNER_IDLE_TIMEOUT_SECONDS",
        "RUNNER_MAX_ANSWER_TOKENS",
    ] {
        assert!(!names.contains(&name), "{name} absent: {names:?}");
    }
}

#[test]
fn config_reads_the_runner_limits_from_the_environment() {
    let env = std::collections::BTreeMap::from([
        (
            "AGENT_RUNTIME_SANDBOX_NAMESPACE",
            "agents-sandbox".to_owned(),
        ),
        (
            "AGENT_RUNTIME_SANDBOX_IMAGE",
            format!("registry.example.test/r@{DIGEST}"),
        ),
        ("AGENT_RUNTIME_SANDBOX_RUNTIME_CLASS", "rc".to_owned()),
        ("AGENT_RUNTIME_SANDBOX_CPU_REQUEST", "100m".to_owned()),
        ("AGENT_RUNTIME_SANDBOX_CPU_LIMIT", "1".to_owned()),
        ("AGENT_RUNTIME_SANDBOX_MEMORY_REQUEST", "128Mi".to_owned()),
        ("AGENT_RUNTIME_SANDBOX_MEMORY_LIMIT", "512Mi".to_owned()),
        (
            "AGENT_RUNTIME_SANDBOX_EPHEMERAL_STORAGE_LIMIT",
            "1Gi".to_owned(),
        ),
        ("AGENT_RUNTIME_SANDBOX_STATE_SIZE_LIMIT", "256Mi".to_owned()),
        (
            "AGENT_RUNTIME_SANDBOX_ACTIVE_DEADLINE_SECONDS",
            "3900".to_owned(),
        ),
        (
            "AGENT_RUNTIME_SANDBOX_BROKER_URL",
            "http://b.test:8080".to_owned(),
        ),
        ("AGENT_RUNTIME_RUNNER_MODEL", "m".to_owned()),
        ("AGENT_RUNTIME_RUNNER_BACKEND", "messages_api".to_owned()),
        ("AGENT_RUNTIME_RUNNER_MAX_REQUESTS", "3".to_owned()),
        ("AGENT_RUNTIME_RUNNER_RETRY_WINDOW_SECONDS", "20".to_owned()),
        (
            "AGENT_RUNTIME_RUNNER_REQUEST_TIMEOUT_SECONDS",
            " 15 ".to_owned(),
        ),
        ("AGENT_RUNTIME_RUNNER_IDLE_TIMEOUT_SECONDS", "45".to_owned()),
        ("AGENT_RUNTIME_RUNNER_MAX_ANSWER_TOKENS", "8192".to_owned()),
    ]);
    let cfg = SandboxConfig::from_lookup(|n| env.get(n).cloned()).expect("valid");
    assert_eq!(
        cfg.runner_limits,
        RunnerLimits {
            max_requests: Some(3),
            retry_window_seconds: Some(20),
            request_timeout_seconds: Some(15),
            idle_timeout_seconds: Some(45),
            max_answer_tokens: Some(8192),
        }
    );
    let names = [
        "AGENT_RUNTIME_RUNNER_MAX_REQUESTS",
        "AGENT_RUNTIME_RUNNER_RETRY_WINDOW_SECONDS",
        "AGENT_RUNTIME_RUNNER_REQUEST_TIMEOUT_SECONDS",
        "AGENT_RUNTIME_RUNNER_IDLE_TIMEOUT_SECONDS",
        "AGENT_RUNTIME_RUNNER_MAX_ANSWER_TOKENS",
    ];
    // Tuning values: unset ones leave the runner defaults (contract section 4).
    let mut unset = env.clone();
    unset.retain(|k, _| !names.contains(k));
    let cfg = SandboxConfig::from_lookup(|n| unset.get(n).cloned()).expect("valid");
    assert_eq!(cfg.runner_limits, RunnerLimits::default());
    for name in names {
        for bad in ["0", "-1", "1.5", "lots"] {
            let mut env = env.clone();
            env.insert(name, bad.to_owned());
            let msg = SandboxConfig::from_lookup(|n| env.get(n).cloned())
                .unwrap_err()
                .to_string();
            assert!(msg.contains(name), "{name}={bad}: {msg}");
        }
    }
}

#[test]
fn backend_env_follows_config() {
    let mut cfg = config();
    cfg.backend = RunnerBackend::MessagesApi;
    let pod = build_pod(&cfg, &request());
    assert_eq!(env_value(&pod, "RUNNER_BACKEND"), "messages_api");
}

#[test]
fn prompt_is_a_literal_env_value_with_no_volume() {
    let pod = pod();
    let var = env(&pod, "RUN_PROMPT");
    assert_eq!(var.value_from, None, "RUN_PROMPT is a literal");
    assert_eq!(var.value.as_deref(), Some(request().prompt.as_str()));
    assert!(
        container(&pod)
            .env
            .as_deref()
            .unwrap_or_default()
            .iter()
            .all(|e| e.name != "RUN_PROMPT_FILE"),
        "RUN_PROMPT_FILE is absent"
    );
    // Only the state dir has a mount and a volume: nothing carries the prompt.
    let state_dir = env_value(&pod, "RUNNER_STATE_DIR");
    for m in container(&pod).volume_mounts.as_deref().unwrap_or_default() {
        assert_eq!(m.mount_path, state_dir, "no prompt mount");
    }
    for v in spec(&pod).volumes.as_deref().unwrap_or_default() {
        assert!(v.secret.is_none(), "no Secret volume");
        assert!(v.config_map.is_none(), "no ConfigMap volume");
    }
}

#[test]
fn state_dir_is_a_writable_empty_dir() {
    let pod = pod();
    let dir = env_value(&pod, "RUNNER_STATE_DIR");
    assert!(dir.starts_with('/'), "absolute path");
    let mount = container(&pod)
        .volume_mounts
        .as_deref()
        .unwrap_or_default()
        .iter()
        .find(|m| m.mount_path == dir)
        .expect("mount at RUNNER_STATE_DIR");
    assert_ne!(mount.read_only, Some(true));
    let volume = spec(&pod)
        .volumes
        .as_deref()
        .unwrap_or_default()
        .iter()
        .find(|v| v.name == mount.name)
        .expect("volume of the state mount");
    assert!(volume.empty_dir.is_some(), "emptyDir volume");
}

#[test]
fn no_env_var_holds_a_credential_shaped_literal() {
    let pod = pod();
    for var in container(&pod).env.as_deref().unwrap_or_default() {
        if let Some(value) = &var.value {
            for bad in ["rtk_", "sk-ant", "sk-", "Bearer ", "eyJ"] {
                assert!(
                    !value.contains(bad),
                    "env {} holds a credential-shaped literal",
                    var.name
                );
            }
        }
    }
    // Only the token comes from a Secret.
    let secret_envs: Vec<&str> = container(&pod)
        .env
        .as_deref()
        .unwrap_or_default()
        .iter()
        .filter(|e| e.value_from.is_some())
        .map(|e| e.name.as_str())
        .collect();
    assert_eq!(secret_envs, ["ANTHROPIC_API_KEY"]);
}

// ---- RBAC: static (CI, no cluster) ----

fn rbac_docs() -> Vec<serde_yaml::Value> {
    use serde::Deserialize;
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/deploy/base/rbac.yaml");
    let text = std::fs::read_to_string(path).expect("read rbac.yaml");
    serde_yaml::Deserializer::from_str(&text)
        .map(|d| serde_yaml::Value::deserialize(d).expect("valid yaml"))
        .filter(|v| !v.is_null())
        .collect()
}

fn s(v: &serde_yaml::Value, key: &str) -> String {
    v[key].as_str().unwrap_or_default().to_owned()
}

fn strings(v: &serde_yaml::Value) -> BTreeSet<String> {
    v.as_sequence()
        .map(|seq| {
            seq.iter()
                .filter_map(|x| x.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default()
}

#[test]
fn rbac_yaml_grants_exactly_the_sandbox_rules() {
    let docs = rbac_docs();
    let kinds: BTreeSet<String> = docs.iter().map(|d| s(d, "kind")).collect();
    assert_eq!(
        kinds,
        BTreeSet::from(["Role".into(), "RoleBinding".into(), "ServiceAccount".into()]),
        "no ClusterRole, no ClusterRoleBinding"
    );

    let role = docs.iter().find(|d| s(d, "kind") == "Role").unwrap();
    assert_eq!(s(&role["metadata"], "namespace"), "agents-sandbox");
    let mut rules: BTreeSet<(Vec<String>, Vec<String>, Vec<String>)> = BTreeSet::new();
    for rule in role["rules"].as_sequence().expect("rules") {
        assert!(
            rule.get("resourceNames").is_none(),
            "no resourceNames rules"
        );
        assert!(rule.get("nonResourceURLs").is_none());
        rules.insert((
            strings(&rule["apiGroups"]).into_iter().collect(),
            strings(&rule["resources"]).into_iter().collect(),
            strings(&rule["verbs"]).into_iter().collect(),
        ));
    }
    let want = |res: &str, verbs: &[&str]| {
        (
            vec![String::new()],
            vec![res.to_owned()],
            verbs.iter().map(|v| v.to_string()).collect::<Vec<_>>(),
        )
    };
    // BTreeSet order of verbs: sorted.
    let expected: BTreeSet<_> = [
        want("pods", &["create", "delete", "get"]),
        want("pods/log", &["get"]),
        want("secrets", &["create", "delete"]),
    ]
    .into_iter()
    .collect();
    assert_eq!(rules, expected);

    let binding = docs.iter().find(|d| s(d, "kind") == "RoleBinding").unwrap();
    assert_eq!(s(&binding["metadata"], "namespace"), "agents-sandbox");
    assert_eq!(s(&binding["roleRef"], "kind"), "Role");
    assert_eq!(s(&binding["roleRef"], "name"), s(&role["metadata"], "name"));
    let subjects = binding["subjects"].as_sequence().expect("subjects");
    assert_eq!(subjects.len(), 1);
    assert_eq!(s(&subjects[0], "kind"), "ServiceAccount");
    assert_eq!(s(&subjects[0], "name"), "agent-runtime");
    assert_eq!(s(&subjects[0], "namespace"), "agents");

    let sa = docs
        .iter()
        .find(|d| s(d, "kind") == "ServiceAccount")
        .unwrap();
    assert_eq!(s(&sa["metadata"], "name"), "agent-runtime");
    assert_eq!(s(&sa["metadata"], "namespace"), "agents");
}

// ---- RBAC: cluster (`kubectl auth can-i`, ignored by default) ----

const SERVICE_ACCOUNT: &str = "system:serviceaccount:agents:agent-runtime";

/// `kubectl auth can-i` is a read-only SelfSubjectAccessReview. The kubeconfig has no default:
/// the test fails if `AGENT_RUNTIME_TEST_KUBECONFIG` is unset.
fn can_i(kubeconfig: &str, verb: &str, resource: &str, namespace: &str) -> bool {
    let (res, sub) = match resource.split_once('/') {
        Some((r, s)) => (r, Some(s)),
        None => (resource, None),
    };
    let mut cmd = std::process::Command::new("kubectl");
    cmd.args(["--kubeconfig", kubeconfig, "auth", "can-i", verb, res]);
    if let Some(sub) = sub {
        cmd.arg(format!("--subresource={sub}"));
    }
    cmd.args(["-n", namespace, "--as", SERVICE_ACCOUNT]);
    let out = cmd.output().expect("run kubectl");
    let answer = String::from_utf8_lossy(&out.stdout);
    match answer.trim() {
        "yes" => true,
        "no" => false,
        other => panic!(
            "unexpected kubectl answer for {verb} {resource} in {namespace}: {other:?} {}",
            String::from_utf8_lossy(&out.stderr)
        ),
    }
}

#[test]
#[ignore = "needs a cluster with T040 applied: set AGENT_RUNTIME_TEST_KUBECONFIG and run with --ignored"]
fn cluster_agent_runtime_can_manage_only_pods_secrets_and_pod_logs_in_sandbox() {
    let kubeconfig = std::env::var("AGENT_RUNTIME_TEST_KUBECONFIG")
        .expect("AGENT_RUNTIME_TEST_KUBECONFIG must point at the test cluster kubeconfig");
    let sandbox = "agents-sandbox";

    let allowed = [
        ("create", "pods"),
        ("get", "pods"),
        ("delete", "pods"),
        ("get", "pods/log"),
        ("create", "secrets"),
        ("delete", "secrets"),
    ];
    for (verb, resource) in allowed {
        assert!(
            can_i(&kubeconfig, verb, resource, sandbox),
            "must be allowed: {verb} {resource} in {sandbox}"
        );
    }

    // Same verbs in other namespaces: denied.
    for ns in ["agents", "default"] {
        for (verb, resource) in allowed {
            assert!(
                !can_i(&kubeconfig, verb, resource, ns),
                "must be denied: {verb} {resource} in {ns}"
            );
        }
    }

    // Other verbs in the sandbox namespace: denied.
    let denied = [
        ("list", "pods"),
        ("watch", "pods"),
        ("patch", "pods"),
        ("update", "pods"),
        ("list", "secrets"),
        ("watch", "secrets"),
        ("patch", "secrets"),
        ("update", "secrets"),
        ("get", "secrets"),
        ("create", "pods/exec"),
        ("get", "pods/exec"),
    ];
    for (verb, resource) in denied {
        assert!(
            !can_i(&kubeconfig, verb, resource, sandbox),
            "must be denied: {verb} {resource} in {sandbox}"
        );
    }

    // Any ConfigMap access: denied.
    for verb in [
        "get", "list", "watch", "create", "update", "patch", "delete",
    ] {
        assert!(
            !can_i(&kubeconfig, verb, "configmaps", sandbox),
            "must be denied: {verb} configmaps in {sandbox}"
        );
    }
}

#[test]
fn the_runner_runs_normally_unless_probe_mode_is_configured() {
    let pod = pod();
    let names: Vec<&str> = container(&pod)
        .env
        .iter()
        .flatten()
        .map(|e| e.name.as_str())
        .collect();
    assert!(!names.contains(&"RUNNER_MODE"), "{names:?}");
    assert!(!names.contains(&"PROBE_EGRESS_URL"), "{names:?}");
}

#[test]
fn probe_mode_sets_the_runner_mode_and_the_egress_target() {
    let mut cfg = config();
    cfg.probe_egress_url = Some("http://mock-model.agents.svc.cluster.local:8089".to_owned());
    let pod = build_pod(&cfg, &request());
    assert_eq!(env_value(&pod, "RUNNER_MODE"), "probe");
    assert_eq!(
        env_value(&pod, "PROBE_EGRESS_URL"),
        "http://mock-model.agents.svc.cluster.local:8089"
    );
    cfg.validate().expect("valid");
    cfg.probe_egress_url = Some("mock-model".to_owned());
    assert!(cfg.validate().is_err(), "the target must be an http(s) URL");
}
