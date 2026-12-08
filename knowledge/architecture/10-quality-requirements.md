---
type: Architecture Section
title: "10. Quality Requirements"
description: "arc42 section 10: all relevant quality requirements, refining the top quality goals with concrete scenarios."
tags: [arc42, architecture, arc42-section-10]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-08T16:19:38Z" }
sources:
  - id: arc42-section-10
    resource: https://github.com/arc42/arc42-template/blob/b0620339647143e1f15a689a97e36ab7fd886b74/EN/adoc/10_quality_requirements.adoc
    title: "arc42 template (EN), section 10: Quality Requirements"
  - id: constitution
    resource: "repository file .specify/memory/constitution.md at commit 073a38a (outside the bundle)"
    title: "Project constitution v3.0.0"
    last_modified: "2026-12-08T16:17:54Z"
---

This section contains all relevant quality requirements. The most important ones are the quality goals of section 1.2 and are only referenced here; this section also captures quality requirements of lesser importance whose partial achievement does not create high risks.[^arc42-section-10]

## Quality Requirements Overview

| Quality | Requirement | Principle |
| --- | --- | --- |
| Security | Agents cannot read the credential; a test proves it for each feature that touches credentials. | I |
| Reliability | Agent work survives failures; side-effect steps are idempotent. | II |
| Controllability | Real-time observe and steer at each depth of the agent tree. | V |
| Isolation | Default-deny sandboxes; stronger boundary for higher-risk work. | IV |
| Efficiency | CPU and memory budgets per component; a regression beyond tolerance fails the build; idle agents hold no compute. | VI |
| Testability | Test-first; no live model calls by default. | VII |
| Portability | One artifact in each environment; configuration only. | VIII |
| Modifiability | Slices are independently deployable and extractable. | IX |

All rows come from the constitution.[^constitution]

## Quality Scenarios

_To be written._ No source defines budgets or tolerances yet; specs define them per component.

[^arc42-section-10]: arc42 template (EN), section 10: Quality Requirements
[^constitution]: Project constitution v3.0.0
