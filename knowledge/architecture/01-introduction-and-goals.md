---
type: Architecture Section
title: "1. Introduction and Goals"
description: "arc42 section 1: the requirements, top quality goals, and stakeholders that drive the architecture."
tags: [arc42, architecture, arc42-section-01]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-09T20:45:00Z" }
sources:
  - id: arc42-section-1
    resource: https://github.com/arc42/arc42-template/blob/b0620339647143e1f15a689a97e36ab7fd886b74/EN/adoc/01_introduction_and_goals.adoc
    title: "arc42 template (EN), section 1: Introduction and Goals"
  - id: owner-requirements
    resource: "requirements stated by the project owner in the Claude Code session of 2026-12-08 (not stored in the repository)"
    title: "Owner requirements (session notes)"
  - id: constitution
    resource: "repository file .specify/memory/constitution.md at commit 073a38a (outside the bundle)"
    title: "Project constitution v3.0.0"
    last_modified: "2026-12-08T16:17:54Z"
  - id: constitution-v3-0-1
    resource: "repository file .specify/memory/constitution.md at commit 1efef05 (outside the bundle)"
    title: "Project constitution v3.0.1"
---

This section describes the relevant requirements and the driving forces that architects and the development team must consider: the underlying business goals, the essential features and functional requirements, the quality goals for the architecture, and the relevant stakeholders and their expectations.[^arc42-section-1]

## Requirements Overview

The project builds an AI agent framework for Claude.[^owner-requirements] Required capabilities:

* Claude agents that use a credential which the user delegates to the framework.
* Built-in tools for agents.
* Handoff between agents, transfer of tasks to multiple agents, and subagents.
* Agent execution in containers and in microVMs, including Kata Containers.
* Real-time control of agents by the user through a UI, a CLI, and an API.
* A stack that is highly optimized for CPU and memory use.
* Agent sessions that use and share the delegated credential without access to it.
* Development on Temporal (temporal.io).

The project constitution turns these requirements into nine principles.[^constitution]

## Quality Goals

The constitution defines these quality goals.[^constitution] Only the first one is marked
non-negotiable; the others have no ranking yet.

* Credential confidentiality: agents never have access to the delegated credential.
* Durability: agent work survives failures and resumes from its last durable step.
* Controllability: users observe and steer each running agent in real time.
* Isolation: each agent action runs inside an isolation boundary.
* Efficiency: each component has measurable CPU and memory budgets. A component is a deployable
  framework service or the sandbox runner, not the UI or the CLI.[^constitution-v3-0-1]

Detailed quality requirements are in [Quality Requirements](10-quality-requirements.md).

## Stakeholders

| Role | Expectation |
| --- | --- |
| User | Delegates a Claude credential; observes and steers agents in real time. |
| Developer | Develops in the dev environment with their own Claude subscription. |
| Maintainer | Approves constitution amendments and reviews the constitution once per minor release. |

The roles come from the constitution.[^constitution] Named people and contact details are not
recorded yet.

[^arc42-section-1]: arc42 template (EN), section 1: Introduction and Goals
[^owner-requirements]: Owner requirements (session notes)
[^constitution]: Project constitution v3.0.0
[^constitution-v3-0-1]: Project constitution v3.0.1
