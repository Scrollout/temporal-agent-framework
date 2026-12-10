---
type: Architecture Decision
title: "ADR-0014: Prompt delivery to the sandbox as an environment variable"
description: "The run prompt reaches the sandbox runner as the plain environment variable RUN_PROMPT in the pod spec; there is no prompt Secret, volume, or file."
tags: [adr, sandbox, runner, prompt]
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-10T22:45:53Z" }
sources:
  - id: research-r14
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/363ceea8d4584c11e92a39f41da3e7b3013d42ef/specs/001-tracer-bullet/research.md?plain=1#L279-L310"
    title: "research.md R14: prompt as plain env var RUN_PROMPT; options; owner decision 2026-12-09"
    last_modified: "2026-12-09T04:34:16+02:00"
  - id: sandbox-pod
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/363ceea8d4584c11e92a39f41da3e7b3013d42ef/services/agent-runtime/internal/sandbox/pod.rs#L316-L344"
    title: "pod.rs pod_name and build_pod: pod run-<runId>, literal RUN_PROMPT, token via secretKeyRef"
    last_modified: "2026-12-09T03:45:23+02:00"
  - id: constitution
    resource: "https://github.com/Scrollout/temporal-agent-framework/blob/073a38a4c6f9281bb5ff5ee15936d7513a0af5ed/.specify/memory/constitution.md?plain=1#L5-L18"
    title: "constitution v3.0.0 principle I: protects the model credential"
    last_modified: "2026-12-08T18:17:54+02:00"
  - id: agent-sdk-hosting
    resource: "https://code.claude.com/docs/en/agent-sdk/hosting"
    title: "Claude Agent SDK hosting: one-shot entrypoint reads TASK_PROMPT env var"
  - id: k8s-job-expansion
    resource: "https://kubernetes.io/docs/tasks/job/parallel-processing-expansion/"
    title: "Kubernetes Jobs with expansions: per-item input baked into the manifest"
  - id: owner-acceptance
    resource: "decision stated by the project owner in the Claude Code session of 2026-12-11: accept ADR-0010 to ADR-0015 (not stored in the repository)"
    title: "Owner decision 2026-12-11: ADR-0010 to ADR-0015 accepted"
  - id: adr-log
    resource: /log.md
    title: "Bundle log: ADR-0014 proposed 2026-12-09, accepted 2026-12-11"
---

# Prompt delivery to the sandbox as an environment variable

The run prompt reaches the sandbox runner as the plain environment variable `RUN_PROMPT` in the
pod spec; there is no prompt Secret, volume, or file.

**Status:** accepted · **Date:** 2026-12-11 (proposed 2026-12-09) · **Decision-makers:** project owner[^owner-acceptance][^adr-log]

## Context and Problem Statement

Each run starts one sandbox pod, `run-<runId>`, with a one-shot runner.[^sandbox-pod] The runner
needs the prompt. The constitution protects the model credential; the prompt is not a credential
and already lives in the workflow input, the activity input, and the stored run.[^constitution][^research-r14]

## Considered Options

* `RUN_PROMPT` as a literal environment value in the pod spec
* Per-run Secret mounted as a file
* ConfigMap or init container
* Pull from control-api with the run token
* Push by stdin or exec
* Long-lived sandbox with a work channel

## Decision Outcome

Chosen option: "`RUN_PROMPT` as a literal environment value in the pod spec", because the prompt
is not a credential and already lives in the workflow input, the activity input, and the stored
run.[^research-r14]

* The pod spec sets `RUN_PROMPT` as a literal environment value.[^sandbox-pod]
* The run token keeps its own per-run Secret, referenced only through `secretKeyRef`.[^sandbox-pod]
* The control-api maximum prompt length caps the size.[^research-r14]

The project owner approved this on 2026-12-09.[^research-r14]

### Consequences

* Good, because there is no extra object, RBAC rule, egress rule, or cleanup step. Reattach by pod
  name needs no extra step, because the spec is fixed at creation.[^research-r14]
* Bad, because `kubectl describe` shows environment values, so the sandbox namespace stays
  readable by operators only. The runner and logs do not echo the prompt.[^research-r14]
* Neutral, because environment variable and Secret size limits are not documented in the sources
  read; a maximum-length run on the dev cluster tests the cap.[^research-r14]

## Pros and Cons of the Options

### Per-run Secret mounted as a file

* Bad, because it adds an extra object and cleanup, with no benefit.[^research-r14]

### ConfigMap or init container

* Bad, because it needs more RBAC or an init image.[^research-r14]

### Pull from control-api with the run token

* Bad, because it needs a new endpoint, authorization, and egress rule.[^research-r14]

### Push by stdin or exec

* Bad, because it needs `pods/attach` or `pods/exec`, and input is lost on reattach.[^research-r14]

### Long-lived sandbox with a work channel

* Bad, because it breaks one pod per run.[^research-r14]

## More Information

Prior art: an Anthropic hosting pattern runs a one-shot entrypoint that "reads the task from the
`TASK_PROMPT` environment variable";[^agent-sdk-hosting] Kubernetes Jobs bake per-item input into
the manifest.[^k8s-job-expansion]

### When to revisit

* Prompts above the cap, such as documents or attachments: pull with a claim check.[^research-r14]
* The prompt must be hidden from readers of pod specs: per-run Secret volume.[^research-r14]
* Multi-turn input: long-lived sandbox or streamed input.[^research-r14]

[^research-r14]: research.md R14: prompt as plain env var RUN_PROMPT; options; owner decision 2026-12-09
[^sandbox-pod]: pod.rs pod_name and build_pod: pod run-<runId>, literal RUN_PROMPT, token via secretKeyRef
[^constitution]: constitution v3.0.0 principle I: protects the model credential
[^agent-sdk-hosting]: Claude Agent SDK hosting: one-shot entrypoint reads TASK_PROMPT env var
[^k8s-job-expansion]: Kubernetes Jobs with expansions: per-item input baked into the manifest
[^owner-acceptance]: Owner decision 2026-12-11: ADR-0010 to ADR-0015 accepted
[^adr-log]: Bundle log: ADR-0014 proposed 2026-12-09, accepted 2026-12-11
