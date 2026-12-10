---
type: Architecture Decision
title: "ADR-0014: Prompt delivery to the sandbox as an environment variable"
description: "The run prompt reaches the sandbox runner as the plain environment variable RUN_PROMPT in the pod spec; there is no prompt Secret, volume, or file."
tags: [adr, sandbox, runner, prompt]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-09T09:15:00Z" }
sources:
  - id: research-r14
    resource: "repository file specs/001-tracer-bullet/research.md, R14, at commit 363ceea (outside the bundle)"
    title: "Research R14: Prompt delivery to the sandbox runner"
  - id: internal-contracts
    resource: "repository file specs/001-tracer-bullet/contracts/internal-contracts.md, section 4 (runner contract), at commit 363ceea (outside the bundle)"
    title: "Internal contracts, section 4: runner"
  - id: sandbox-pod
    resource: "repository file services/agent-runtime/internal/sandbox/pod.rs at commit 363ceea (outside the bundle)"
    title: "Sandbox pod spec (task T042)"
  - id: constitution
    resource: "repository file .specify/memory/constitution.md at commit 073a38a (outside the bundle)"
    title: "Project constitution v3.0.0"
    last_modified: "2026-12-08T16:17:54Z"
  - id: agent-sdk-hosting
    resource: "https://code.claude.com/docs/en/agent-sdk/hosting"
    title: "Claude Agent SDK: hosting (quoted in research R14)"
  - id: k8s-job-expansion
    resource: "https://kubernetes.io/docs/tasks/job/parallel-processing-expansion/"
    title: "Kubernetes: parallel processing using expansions (cited in research R14)"
---

The run prompt reaches the sandbox runner as the plain environment variable `RUN_PROMPT` in the
pod spec; there is no prompt Secret, volume, or file.

## Context

Each run starts one sandbox pod, `run-<runId>`, with a one-shot runner.[^sandbox-pod] The runner
needs the prompt. The constitution protects the model credential; the prompt is not a credential
and already lives in the workflow input, the activity input, and the stored run.[^constitution][^research-r14]

## Decision

* The pod spec sets `RUN_PROMPT` as a literal environment value.[^sandbox-pod][^internal-contracts]
* The run token keeps its own per-run Secret, referenced only through `secretKeyRef`.[^sandbox-pod]
* The control-api maximum prompt length caps the size.[^research-r14]

The project owner approved this on 2026-12-09.[^research-r14]

## Consequences

* No extra object, RBAC rule, egress rule, or cleanup step. Reattach by pod name needs no extra
  step, because the spec is fixed at creation.[^research-r14]
* `kubectl describe` shows environment values, so the sandbox namespace stays readable by operators
  only. The runner and logs do not echo the prompt.[^research-r14]
* Environment variable and Secret size limits are not documented in the sources read; a
  maximum-length run on the dev cluster tests the cap.[^research-r14]

## Alternatives

* Per-run Secret mounted as a file: extra object and cleanup, no benefit.[^research-r14]
* ConfigMap or init container: more RBAC or an init image.[^research-r14]
* Pull from control-api with the run token: new endpoint, authorization, and egress rule.[^research-r14]
* Push by stdin or exec: needs `pods/attach` or `pods/exec`; input is lost on reattach.[^research-r14]
* Long-lived sandbox with a work channel: breaks one pod per run.[^research-r14]

Prior art: an Anthropic hosting pattern runs a one-shot entrypoint that "reads the task from the
`TASK_PROMPT` environment variable";[^agent-sdk-hosting] Kubernetes Jobs bake per-item input into
the manifest.[^k8s-job-expansion]

## When to revisit

* Prompts above the cap, such as documents or attachments: pull with a claim check.[^research-r14]
* The prompt must be hidden from readers of pod specs: per-run Secret volume.[^research-r14]
* Multi-turn input: long-lived sandbox or streamed input.[^research-r14]

[^research-r14]: Research R14: Prompt delivery to the sandbox runner
[^internal-contracts]: Internal contracts, section 4: runner
[^sandbox-pod]: Sandbox pod spec (task T042)
[^constitution]: Project constitution v3.0.0
[^agent-sdk-hosting]: Claude Agent SDK: hosting (quoted in research R14)
[^k8s-job-expansion]: Kubernetes: parallel processing using expansions (cited in research R14)
