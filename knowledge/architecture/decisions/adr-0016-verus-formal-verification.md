---
type: Architecture Decision
title: "ADR-0016: Verus for formal verification of security-critical Rust logic"
description: "Pure, synchronous, security-critical Rust functions are formally verified with Verus at a pinned release; async, I/O, and framework code stay covered by tests only."
tags: [adr, verification, verus, rust, security, testing]
status: draft
generated: { by: "claude-code/claude-opus-5-5", at: "2026-12-09T12:00:00Z" }
sources:
  - id: verus-readme
    resource: https://github.com/verus-lang/verus
    title: "Verus repository README"
  - id: verus-install
    resource: https://github.com/verus-lang/verus/blob/main/INSTALL.md
    title: "Verus INSTALL.md"
  - id: verus-release
    resource: https://github.com/verus-lang/verus/releases/tag/release/0.2026.12.06.d8ac11a
    title: "Verus release 0.2026.12.06.d8ac11a"
    last_modified: "2026-12-07T06:31:41Z"
  - id: verus-toolchain
    resource: https://github.com/verus-lang/verus/blob/release/0.2026.12.06.d8ac11a/rust-toolchain.toml
    title: "Verus rust-toolchain.toml at release 0.2026.12.06.d8ac11a"
  - id: verus-z3
    resource: https://github.com/verus-lang/verus/blob/release/0.2026.12.06.d8ac11a/source/tools/get-z3.sh
    title: "Verus get-z3.sh at release 0.2026.12.06.d8ac11a"
  - id: verus-license
    resource: https://github.com/verus-lang/verus/blob/main/LICENSE
    title: "Verus LICENSE"
  - id: verus-guide-overview
    resource: https://verus-lang.github.io/verus/guide/
    title: "Verus guide: overview"
  - id: verus-guide-modes
    resource: https://verus-lang.github.io/verus/guide/modes.html
    title: "Verus guide: spec, proof, and exec modes"
  - id: verus-guide-erasure
    resource: https://verus-lang.github.io/verus/guide/erasure.html
    title: "Verus guide: ghost code erasure"
  - id: verus-guide-features
    resource: https://verus-lang.github.io/verus/guide/features.html
    title: "Verus guide: supported Rust features"
    last_modified: "2026-05-13"
  - id: verus-guide-macro
    resource: https://verus-lang.github.io/verus/guide/verus_macro_intro.html
    title: "Verus guide: the verus! macro"
  - id: verus-guide-cargo
    resource: https://verus-lang.github.io/verus/guide/cargo_verus.html
    title: "Verus guide: cargo verus"
  - id: verus-guide-unverified
    resource: https://verus-lang.github.io/verus/guide/calling-unverified-from-verified.html
    title: "Verus guide: calling unverified code from verified code"
  - id: verus-guide-tcb
    resource: https://verus-lang.github.io/verus/guide/tcb.html
    title: "Verus guide: trusted computing base"
  - id: verus-crate
    resource: https://crates.io/crates/vstd
    title: "vstd crate on crates.io"
  - id: repo-code
    resource: "repository files services/credential-broker/internal/tokens/mod.rs, services/credential-broker/Cargo.toml, and libs/telemetry/src/lib.rs at commit e9c45ff (outside the bundle)"
    title: "Credential broker and telemetry source"
  - id: constitution
    resource: "repository file .specify/memory/constitution.md at commit e9c45ff (outside the bundle)"
    title: "Project constitution v3.0.0"
---

Pure, synchronous, security-critical Rust functions are formally verified with Verus at a pinned
release. Async, I/O, and framework code stay covered by tests only. Verification adds to the
test-first rule; it does not replace it.

## Context

The constitution requires tests before implementation, and a test that proves an agent cannot read
the credential when a feature touches credentials.[^constitution] Tests show the absence of a
failure only for the inputs they try. Some small functions guard the credential boundary, e.g.
the run-token format and hash, `run_id` validation in the credential broker, and log redaction in
the telemetry library.[^repo-code]

Verus is "a tool for verifying the correctness of code written in Rust", released under the MIT
License.[^verus-readme][^verus-license] Its main goal is full functional correctness of low-level
systems code. Verification is static and adds no run-time checks.[^verus-guide-overview] Facts
that drive this decision:

* **Modes**: code is `spec`, `proof`, or `exec`. `spec` and `proof` are ghost code; `exec` is
  ordinary Rust and the default.[^verus-guide-modes] Ghost code is removed from the executable.[^verus-guide-erasure]
* **Scope of a crate**: Verus verifies the code inside the `verus!` macro and ignores code outside
  it.[^verus-guide-macro] A crate opts in with `[package.metadata.verus] verify = true`; each
  workspace crate opts in on its own, and other crates compile normally.[^verus-guide-cargo]
* **Normal builds**: plain `cargo build` still builds crates with Verus annotations. `cargo verus
  verify` checks without building; `cargo verus build` checks and builds.[^verus-guide-cargo]
  Verified code depends on the `vstd` crate.[^verus-guide-cargo][^verus-crate]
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

The broker and the control API are async services on axum, tokio, and sqlx.[^repo-code] Verus
cannot verify that code.[^verus-guide-features]

## Decision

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

## Consequences

* A proof covers all inputs of a verified function, not only the tested ones.[^verus-guide-overview]
* The proof is only as strong as its spec and its trusted items. Reviews must read the `ensures`
  clauses and the trusted list.[^verus-guide-tcb]
* CI needs the Verus binary and Rust 1.100.1 for the verify job, in addition to the project
  toolchain.[^verus-toolchain]
* Verus can break between releases; the pin limits this but upgrades need work.[^verus-readme]
* Async, database, and HTTP code gets no proof. The credential probe and integration tests stay the
  main evidence for the credential boundary.[^verus-guide-features][^constitution]

## Alternatives

* Tests only: the current state. No proof for all inputs.
* Verify whole services: not possible, because async code is not supported.[^verus-guide-features]
* Other Rust verifiers (e.g. Kani, Prusti, Creusot): not researched in this decision.

## Open questions

* Which functions to verify first, and which spec each must meet.
* Which file holds the Verus pin, and whether the `rustfmt` and lint setup accept `verus!` blocks.
* The project owner has not yet approved this decision.

[^verus-readme]: Verus repository README
[^verus-install]: Verus INSTALL.md
[^verus-release]: Verus release 0.2026.12.06.d8ac11a
[^verus-toolchain]: Verus rust-toolchain.toml at release 0.2026.12.06.d8ac11a
[^verus-z3]: Verus get-z3.sh at release 0.2026.12.06.d8ac11a
[^verus-license]: Verus LICENSE
[^verus-guide-overview]: Verus guide: overview
[^verus-guide-modes]: Verus guide: spec, proof, and exec modes
[^verus-guide-erasure]: Verus guide: ghost code erasure
[^verus-guide-features]: Verus guide: supported Rust features
[^verus-guide-macro]: Verus guide: the verus! macro
[^verus-guide-cargo]: Verus guide: cargo verus
[^verus-guide-unverified]: Verus guide: calling unverified code from verified code
[^verus-guide-tcb]: Verus guide: trusted computing base
[^verus-crate]: vstd crate on crates.io
[^repo-code]: Credential broker and telemetry source
[^constitution]: Project constitution v3.0.0
