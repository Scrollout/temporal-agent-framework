---
type: Architecture Section
title: "3. Context and Scope"
description: "arc42 section 3: delimits the system from its communication partners and specifies its external interfaces."
tags: [arc42, architecture, arc42-section-03]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-08T16:34:42Z" }
sources:
  - id: arc42-section-3
    resource: https://github.com/arc42/arc42-template/blob/b0620339647143e1f15a689a97e36ab7fd886b74/EN/adoc/03_context_and_scope.adoc
    title: "arc42 template (EN), section 3: Context and Scope"
  - id: constitution
    resource: "repository file .specify/memory/constitution.md at commit 073a38a (outside the bundle)"
    title: "Project constitution v3.0.0"
    last_modified: "2026-12-08T16:17:54Z"
  - id: owner-requirements
    resource: "requirements stated by the project owner in the Claude Code session of 2026-12-08 (not stored in the repository)"
    title: "Owner requirements (session notes)"
  - id: constitution-extract
    resource: "repository file specs/_backlog/constitution-extract.md at commit 073a38a (outside the bundle; not in force)"
    title: "Extracted constitution detail (draft v2.1.0, not in force)"
---

Context and scope delimits the system (its scope) from all its communication partners (neighboring systems and users, the context of the system), and thereby specifies the external interfaces. If necessary, the business context (domain-specific inputs and outputs) is separated from the technical context (channels, protocols, hardware).[^arc42-section-3]

## Business Context

| Communication partner | Input to the framework | Output from the framework |
| --- | --- | --- |
| User (through UI, CLI, or API) | Delegated credential; control actions (observe, steer) | Agent output and events in real time |
| Claude (Anthropic) | Model responses | Model requests, authenticated with the delegated credential |
| Temporal | Durable execution state | Agent work as durable executions |

The partners come from the owner requirements and the constitution.[^owner-requirements]
[^constitution] The UI and the CLI are clients of the API.[^constitution]

## Technical Context

The channels below come from the extracted constitution detail. They are draft proposals, not in
force, until specs confirm them.[^constitution-extract]

| Channel | Technical detail (draft) |
| --- | --- |
| User → framework | A versioned API. The UI and the CLI are API clients; the CLI supports JSON output. |
| Control actions → agents | Each control operation maps to a Temporal signal, query, or update. |
| Agents → Claude | Model calls leave the sandbox through an egress path that the credential broker controls; the broker attaches the credential at egress. |
| Service → service | Temporal Nexus endpoints or the versioned API. |
| Service endpoints | Each service exports HTTP or gRPC by binding to a port from configuration. |

[^arc42-section-3]: arc42 template (EN), section 3: Context and Scope
[^constitution]: Project constitution v3.0.0
[^owner-requirements]: Owner requirements (session notes)
[^constitution-extract]: Extracted constitution detail (draft v2.1.0, not in force)
