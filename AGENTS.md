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

Scope: chat replies, specs, plans, docs, commit messages, PR descriptions.

- Start each chat reply with "**TL;DR**:" and one line with the result or answer. Details follow.
- Write ASD-STE100 Simplified Technical English: active voice, one instruction per sentence, max 20 words per instruction, max 25 per description. One idea per line.
- Use the imperative: "Run the script", not "You should run the script".
- Write conditions as "If X: do Y".
- Give examples inline with "e.g." and arrows (→).
- Use bold only for key points and lead-ins.
- No hedging or filler: "perhaps", "might want to", "basically", "just".
- No first-person narration: "Branch created", not "I created the branch".
- Use RFC 2119 keywords (MUST, SHOULD, MAY) only in the constitution and specs, as defined there; never in chat.

Example: "I think it might be a good idea to maybe split this requirement." → "If a requirement has two triggers: split it."

## Spec-driven development (GitHub Spec Kit)

This project uses [Spec Kit](https://github.com/github/spec-kit) with the `git` extension (feature branches per spec).

- Project principles: `.specify/memory/constitution.md` — follow them.
- Workflow: `/speckit-constitution` → `/speckit-specify` → (`/speckit-clarify`) → `/speckit-plan` → (`/speckit-checklist`) → `/speckit-tasks` → (`/speckit-analyze`) → `/speckit-implement`.
- Git helpers: `/speckit-git-feature`, `/speckit-git-commit`, `/speckit-git-validate`, `/speckit-git-remote`, `/speckit-git-initialize`.
- Feature specs, plans and tasks live under `specs/<feature>/`.

## Knowledge base (Open Knowledge Format, OKF v0.3)

Project knowledge lives in the OKF bundle `knowledge/`. Its scope: the `description` in `knowledge/index.md`.

- If you write, update, migrate, or verify knowledge: use the `okf-generate` skill and follow all its rules.
- If you answer from the bundle: use the `okf-consume` skill.
- Done = `task knowledge` passes. CI runs it; warnings fail.
- Do not edit `.claude/skills/okf-*`. To update them: re-copy from `open-knowledge-format/open-knowledge-format`. Pinned commit: `527e81a`.
- Do not use `GoogleCloudPlatform/open-knowledge-format`; it is deprecated.

## Notes for agents

- This file is the single source of truth for agent instructions. `CLAUDE.md` imports it — edit this file, not `CLAUDE.md`.
