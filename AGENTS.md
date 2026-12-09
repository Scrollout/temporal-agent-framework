# AGENTS.md

Guidance for AI coding agents (Claude Code, Codex, Cursor, etc.) working in this repository.

## Project overview

_TODO: describe what this project is and its goals._

## Setup

- Install [Task](https://taskfile.dev) at the version pinned in `.github/workflows/ci.yml` (`TASK_VERSION`).
- If `cargo` is not found: `export PATH=$HOME/.cargo/bin:$PATH`.

## Build, test, and run

Run `task --list` from the repo root. It lists every task with a description, e.g. `task control-api:test`, `task ui:lint`.

- Each component has its own `Taskfile.yml`. In a component directory, `task <name>` works too.
- `task <component>:ci` runs exactly what CI runs for that component. CI calls the same tasks.
- To change a build, lint, or test command: edit the Taskfile, not `ci.yml` or this file.

## Project structure

_TODO: outline key directories and files._

## Conventions

- Follow the existing code style and patterns in the codebase.
- Keep changes focused; avoid unrelated refactors.
- Add or update tests alongside code changes.
- Never commit secrets (`.env`, credentials, keys).

## Voice and style

Applies to chat replies, specs, plans, docs, commit messages, and PR descriptions.

- Start each chat reply with "**TL;DR**:" and one line stating the result or answer; details follow
- Be direct and imperative: "Run the script", "Load the file", "Do not edit core templates"
- Keep sentences short; one idea per line. 
- Use ASD-STE100 standard English: simple, clear, unambiguous.
- Write conditions as "If X: do Y"
- Give concrete examples inline with "e.g." and arrows (→)
- Use bold only for key points or lead-ins
- Do not hedge or add filler: no "perhaps", "might want to", "basically", "just"
- Do not narrate in first person: write "Branch created", not "I created the branch"
- Use MUST / SHOULD / MAY only in technical specifications (constitution, specs) as defined in RFC 2119 (updated by RFC 8174); not in chat

Example:
- Avoid: "I think it might be a good idea to maybe split this requirement."
- Prefer: "If a requirement has two triggers: split it."

## Spec-driven development (GitHub Spec Kit)

This project uses [Spec Kit](https://github.com/github/spec-kit) with the `git` extension (feature branches per spec).

- Project principles: `.specify/memory/constitution.md` — follow them.
- Workflow: `/speckit-constitution` → `/speckit-specify` → (`/speckit-clarify`) → `/speckit-plan` → (`/speckit-checklist`) → `/speckit-tasks` → (`/speckit-analyze`) → `/speckit-implement`.
- Git helpers: `/speckit-git-feature`, `/speckit-git-commit`, `/speckit-git-validate`, `/speckit-git-remote`, `/speckit-git-initialize`.
- Feature specs, plans and tasks live under `specs/<feature>/`.

## Knowledge base (Open Knowledge Format, OKF v0.3)

Project knowledge lives in the OKF bundle at `knowledge/`, following the official spec:
https://github.com/open-knowledge-format/open-knowledge-format/blob/main/SPEC.md
(vendored skills pinned to commit `527e81a`; the older `GoogleCloudPlatform/open-knowledge-format` repo is deprecated).

- To write, update, migrate, or verify knowledge: use the `okf-generate` skill (`.claude/skills/okf-generate/`). Follow its rules strictly — only sourced facts, `sources` + `[^id]` footnotes, honest `generated.by` (e.g. `claude-code/<model>`), never self-add `verified`, never invent computations.
- To answer from the bundle: use the `okf-consume` skill and report trust tier, status, and freshness.
- Every change must update the directory's `index.md` and the bundle `log.md`, then pass:
  `python3 .claude/skills/okf-generate/scripts/validate.py knowledge`
- Do not edit the vendored skills; update them by re-copying from the upstream repo.

## Notes for agents

- This file is the single source of truth for agent instructions. `CLAUDE.md` imports it — edit this file, not `CLAUDE.md`.
