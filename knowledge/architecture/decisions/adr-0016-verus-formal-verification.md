---
type: Architecture Decision
title: "ADR-0016: Verus for formal verification of security-critical Rust logic"
description: "Pure, synchronous, security-critical Rust functions are formally verified with Verus at a pinned release; async, I/O, and framework code stay covered by tests only."
tags: [adr, verification, verus, rust, security, testing]
status: deprecated
superseded_by: /architecture/decisions/adr-0021-formal-verification.md
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-11T19:25:43Z" }
sources:
  - id: verus-readme
    resource: https://github.com/verus-lang/verus/blob/d8ac11accc6e2977d3f2b528d81cca437b47f18f/README.md
    title: "Verus README at release 0.2026.12.06.d8ac11a: Rust verifier, under active development"
    last_modified: "2026-10-30T17:10:15Z"
  - id: verus-install
    resource: https://github.com/verus-lang/verus/blob/d8ac11accc6e2977d3f2b528d81cca437b47f18f/INSTALL.md
    title: "Verus INSTALL.md at release 0.2026.12.06.d8ac11a: weekly releases, rolling pre-release tracks main"
    last_modified: "2026-07-02T15:17:10Z"
  - id: verus-release
    resource: https://github.com/verus-lang/verus/releases/tag/release/0.2026.12.06.d8ac11a
    title: "Verus release 0.2026.12.06.d8ac11a: published 2026-12-07, prebuilt binaries per OS and CPU"
    last_modified: "2026-12-07T06:31:41Z"
  - id: verus-toolchain
    resource: "https://github.com/verus-lang/verus/blob/d8ac11accc6e2977d3f2b528d81cca437b47f18f/rust-toolchain.toml#L2"
    title: "Verus rust-toolchain.toml at release 0.2026.12.06.d8ac11a: Rust 1.100.1"
    last_modified: "2026-12-02T16:55:19Z"
  - id: verus-z3
    resource: "https://github.com/verus-lang/verus/blob/d8ac11accc6e2977d3f2b528d81cca437b47f18f/source/tools/get-z3.sh#L3"
    title: "Verus get-z3.sh at release 0.2026.12.06.d8ac11a: Z3 4.16.0"
    last_modified: "2026-10-22T21:11:18Z"
  - id: verus-license
    resource: https://github.com/verus-lang/verus/blob/d8ac11accc6e2977d3f2b528d81cca437b47f18f/LICENSE
    title: "Verus LICENSE at release 0.2026.12.06.d8ac11a: MIT License"
    last_modified: "2021-11-05T16:21:26Z"
  - id: verus-guide-overview
    resource: https://verus-lang.github.io/verus/guide/
    title: "Verus guide, overview: static verification of full functional correctness, no run-time checks"
  - id: verus-guide-modes
    resource: https://verus-lang.github.io/verus/guide/modes.html
    title: "Verus guide, modes: spec and proof are ghost code, exec is the default"
  - id: verus-guide-erasure
    resource: https://verus-lang.github.io/verus/guide/erasure.html
    title: "Verus guide, erasure: ghost code is removed from the executable"
  - id: verus-guide-features
    resource: https://verus-lang.github.io/verus/guide/features.html
    title: "Verus guide, supported features: no async, I/O, Mutex, Drop, or Serialize"
    last_modified: "2026-05-13"
  - id: verus-guide-macro
    resource: https://verus-lang.github.io/verus/guide/verus_macro_intro.html
    title: "Verus guide, verus! macro: only code inside the macro is verified"
  - id: verus-guide-cargo
    resource: https://verus-lang.github.io/verus/guide/cargo_verus.html
    title: "Verus guide, cargo verus: per-crate opt-in, verify and build commands, vstd dependency"
  - id: verus-guide-unverified
    resource: https://verus-lang.github.io/verus/guide/calling-unverified-from-verified.html
    title: "Verus guide, calling unverified code: external_body and assume_specification"
  - id: verus-guide-tcb
    resource: https://verus-lang.github.io/verus/guide/tcb.html
    title: "Verus guide, trusted computing base: --no-cheating and verus::trusted"
  - id: repo-code
    resource: https://github.com/Scrollout/temporal-agent-framework/tree/e9c45ff87bf4561b5778ee88dc2e1bbecbc9409e
    title: "Repo at e9c45ff, credential-broker tokens/mod.rs and Cargo.toml, telemetry lib.rs: token, run_id, redaction; async axum/tokio/sqlx"
  - id: constitution
    resource: https://github.com/Scrollout/temporal-agent-framework/blob/e9c45ff87bf4561b5778ee88dc2e1bbecbc9409e/.specify/memory/constitution.md
    title: "Constitution v3.0.0, principles I and VII: credential test, tests before implementation"
    last_modified: "2026-12-08T18:17:54+02:00"
  - id: adr-log
    resource: /log.md
    title: "Bundle log 2026-12-09: ADR-0016 added as draft (proposed); 2026-12-11: superseded by ADR-0021"
  - id: adr-0021
    resource: /architecture/decisions/adr-0021-formal-verification.md
    title: "ADR-0021: Kani for function proofs, Quint models for the protocol; supersedes ADR-0016"
---

# Verus for formal verification of security-critical Rust logic

Pure, synchronous, security-critical Rust functions are formally verified with Verus at a pinned
release. Async, I/O, and framework code stay covered by tests only. Verification adds to the
test-first rule; it does not replace it.

**Status:** superseded by [ADR-0021](adr-0021-formal-verification.md) (2026-12-11) · **Date:** 2026-12-09 (proposed, never accepted) · **Decision-makers:** project owner[^adr-log]

## Context and Problem Statement

The constitution requires tests before implementation, and a test that proves an agent cannot read
the credential when a feature touches credentials.[^constitution] Tests show the absence of a
failure only for the inputs they try. Some small functions guard the credential boundary, e.g.
the run-token format and hash, `run_id` validation in the credential broker, and log redaction in
the telemetry library.[^repo-code]

Verus is "a tool for verifying the correctness of code written in Rust", released under the MIT
License.[^verus-readme][^verus-license] Its main goal is full functional correctness of low-level
systems code. Verification is static and adds no run-time checks.[^verus-guide-overview]

The broker and the control API are async services on axum, tokio, and sqlx.[^repo-code] Verus
cannot verify that code.[^verus-guide-features]

## Decision Drivers

* **Modes**: code is `spec`, `proof`, or `exec`. `spec` and `proof` are ghost code; `exec` is
  ordinary Rust and the default.[^verus-guide-modes] Ghost code is removed from the executable.[^verus-guide-erasure]
* **Scope of a crate**: Verus verifies the code inside the `verus!` macro and ignores code outside
  it.[^verus-guide-macro] A crate opts in with `[package.metadata.verus] verify = true`; each
  workspace crate opts in on its own, and other crates compile normally.[^verus-guide-cargo]
* **Normal builds**: plain `cargo build` still builds crates with Verus annotations. `cargo verus
  verify` checks without building; `cargo verus build` checks and builds.[^verus-guide-cargo]
  Verified code depends on the `vstd` crate.[^verus-guide-cargo]
* **Unsupported Rust**: async functions, async blocks, and `await` are not supported. Printing and
  I/O, `Pin`, std `Mutex`/`RwLock`, `Drop`, and `serde::Serialize` are not supported. Trait objects,
  iterators, `for` loops, and multi-crate projects are partially supported.[^verus-guide-features]
* **Trusted code**: `#[verifier::external_body]` and `assume_specification` add unverified
  assumptions. `--no-cheating` rejects them unless the code is marked `#[verus::trusted]`.[^verus-guide-unverified][^verus-guide-tcb]
* **Maturity**: Verus is "under _active development_. Features may be broken and/or
  missing".[^verus-readme] Releases are weekly; the rolling release tracks `main` and is a
  pre-release.[^verus-install]
* **Pinned release**: `release/0.2026.12.06.d8ac11a`, published 2026-12-07, with prebuilt
  binaries for Linux, macOS, and Windows on x86 and arm64.[^verus-release] It requires Rust
  toolchain 1.100.1 and uses Z3 4.16.0.[^verus-toolchain][^verus-z3]

## Considered Options

* Verus for pure, synchronous functions on a security boundary
* Tests only
* Verify whole services
* Other Rust verifiers (e.g. Kani, Prusti, Creusot)

## Decision Outcome

Chosen option: "Verus for pure, synchronous functions on a security boundary", because tests show
the absence of a failure only for the inputs they try, a proof covers all inputs of a verified
function, and Verus cannot verify async code.[^verus-guide-overview][^verus-guide-features]

* Verify with Verus only pure, synchronous functions on a security boundary. Candidates:
  run-token format and hash, `run_id` validation, and log redaction.[^repo-code]
* Put each verified function in its own module inside a `verus!` block, with no I/O and no async.
  Async handlers call it as ordinary Rust.[^verus-guide-macro][^verus-guide-features]
* Opt in per crate with `[package.metadata.verus] verify = true`; crates without verified code do
  not change.[^verus-guide-cargo]
* Pin the Verus release, its Rust toolchain, and the `vstd` version in one place, like other
  pinned versions ([ADR-0011](adr-0011-postgresql-and-pinned-versions.md)). Upgrade on purpose,
  not with each weekly release.[^verus-install][^verus-release]
* Run `cargo verus verify -- --no-cheating` in CI for opted-in crates. Each `external_body`,
  `assume_specification`, or `#[verus::trusted]` item needs a written reason.[^verus-guide-cargo][^verus-guide-tcb]
* Keep tests for verified functions. Tests still come first ([ADR-0007](adr-0007-spec-driven-development.md)).[^constitution]
* Production builds use plain `cargo build`; the shipped binary has no Verus dependency at run
  time beyond `vstd`.[^verus-guide-cargo][^verus-guide-erasure]

### Consequences

* Good, because a proof covers all inputs of a verified function, not only the tested
  ones.[^verus-guide-overview]
* Bad, because the proof is only as strong as its spec and its trusted items. Reviews must read
  the `ensures` clauses and the trusted list.[^verus-guide-tcb]
* Bad, because CI needs the Verus binary and Rust 1.100.1 for the verify job, in addition to the
  project toolchain.[^verus-toolchain]
* Bad, because Verus can break between releases; the pin limits this but upgrades need
  work.[^verus-readme]
* Bad, because async, database, and HTTP code gets no proof. The credential probe and integration
  tests stay the main evidence for the credential boundary.[^verus-guide-features][^constitution]

## Pros and Cons of the Options

### Tests only

The current state.

* Bad, because there is no proof for all inputs.

### Verify whole services

* Bad, because it is not possible: async code is not supported.[^verus-guide-features]

### Other Rust verifiers (e.g. Kani, Prusti, Creusot)

Not researched in this decision.

## More Information

**Superseded (2026-12-11).** [ADR-0021](adr-0021-formal-verification.md) supersedes this decision.
Kani proves the functions on unchanged Rust code, bounded by input size; Verus would need a rewrite
inside `verus!` and has weak `str` support. Quint models prove the run lifecycle protocol, which
Verus cannot check. No crate ever had Verus configuration. The text below is the original
decision.[^adr-0021]

### Open questions

* Which functions to verify first, and which spec each must meet.
* Which file holds the Verus pin, and whether the `rustfmt` and lint setup accept `verus!` blocks.

[^verus-readme]: Verus README at release 0.2026.12.06.d8ac11a: Rust verifier, under active development
[^verus-install]: Verus INSTALL.md at release 0.2026.12.06.d8ac11a: weekly releases, rolling pre-release tracks main
[^verus-release]: Verus release 0.2026.12.06.d8ac11a: published 2026-12-07, prebuilt binaries per OS and CPU
[^verus-toolchain]: Verus rust-toolchain.toml at release 0.2026.12.06.d8ac11a: Rust 1.100.1
[^verus-z3]: Verus get-z3.sh at release 0.2026.12.06.d8ac11a: Z3 4.16.0
[^verus-license]: Verus LICENSE at release 0.2026.12.06.d8ac11a: MIT License
[^verus-guide-overview]: Verus guide, overview: static verification of full functional correctness, no run-time checks
[^verus-guide-modes]: Verus guide, modes: spec and proof are ghost code, exec is the default
[^verus-guide-erasure]: Verus guide, erasure: ghost code is removed from the executable
[^verus-guide-features]: Verus guide, supported features: no async, I/O, Mutex, Drop, or Serialize
[^verus-guide-macro]: Verus guide, verus! macro: only code inside the macro is verified
[^verus-guide-cargo]: Verus guide, cargo verus: per-crate opt-in, verify and build commands, vstd dependency
[^verus-guide-unverified]: Verus guide, calling unverified code: external_body and assume_specification
[^verus-guide-tcb]: Verus guide, trusted computing base: --no-cheating and verus::trusted
[^repo-code]: Repo at e9c45ff, credential-broker tokens/mod.rs and Cargo.toml, telemetry lib.rs: token, run_id, redaction; async axum/tokio/sqlx
[^constitution]: Constitution v3.0.0, principles I and VII: credential test, tests before implementation
[^adr-log]: Bundle log 2026-12-09: ADR-0016 added as draft (proposed); 2026-12-11: superseded by ADR-0021
[^adr-0021]: ADR-0021: Kani for function proofs, Quint models for the protocol; supersedes ADR-0016
