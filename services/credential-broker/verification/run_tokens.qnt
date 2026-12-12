// -*- mode: Bluespec; -*-
// # Run tokens and audit model (credential-broker)
//
// Scope: the run_tokens and credential_use_records tables and the calls that write them.
// Owner: credential-broker. Spec: specs/002-formal-verification (User Story 1, T020).
// The model describes these files. A change to one of them needs a change here:
// - internal/tokens/mod.rs (`store`: revoke_active.sql and insert.sql in one transaction; `revoke`)
// - queries/tokens/insert.sql, revoke_active.sql
// - migrations/0002_run_tokens.sql (partial unique index on active tokens; consume_run_token)
// - queries/proxy/consume.sql, begin_use.sql, complete_use.sql, insert_use_record.sql
// - migrations/0004_credential_use_pending.sql (begin_credential_use, complete_credential_use)
// - internal/proxy/mod.rs (order: token check, begin_use, upstream call, complete_use)
// - internal/sweep.rs, queries/audit/end_stale.sql, migrations/0006_credential_use_sweep.sql
//   (the audit sweeper: end_stale_credential_uses; T095)
//
// ## Platform assumptions (FR-009)
// - PostgreSQL READ COMMITTED (https://www.postgresql.org/docs/16/transaction-iso.html#XACT-READ-COMMITTED).
// - consume_run_token counts in one conditional UPDATE. Its row lock serializes the calls on one
//   token, and the waiting UPDATE checks its WHERE clause again
//   (https://www.postgresql.org/docs/16/sql-update.html). So a consume is one atomic step.
// - complete_credential_use is one conditional UPDATE (`outcome = 'pending'`): one atomic step.
// - The issue transaction (revoke the active token, insert the new one) commits at once. The
//   partial unique index run_tokens_active_run_id_idx rejects a second active token of a run
//   (unique violation → 409 "Concurrent issue"). The model checks the index as a guard of issue.
// - Token expiry: expires_at < now() becomes true at some time. The model has an `expire` step
//   at any time; a token never becomes valid again.
// - end_stale_credential_uses is one conditional UPDATE (`outcome = 'pending'` and older than the
//   sweep age): one atomic step. A completion that races with it waits for the row lock and then
//   changes nothing (its WHERE clause asks for 'pending'), as `complete` on a swept record.
//
// ## Timing assumption (P-AUDIT-03)
// - Time advances in ticks (`tick`). One tick ages each pending record by 1. Only a pending record
//   has an age (0 otherwise): no property reads the age of a final record. The sweeper timer (internal/sweep.rs) sweeps at least once per SWEEP_INTERVAL ticks:
//   `tick` is enabled only while fewer than SWEEP_INTERVAL ticks passed since the last sweep.
// - Each sweep succeeds. A sweep that fails (database down, broker down) breaks the assumption;
//   the invariant probe (probe-credential-broker) counts the old pending records at runtime then.
// - Mapping to the code: one tick of the interval is SWEEP_INTERVAL ticks for
//   BROKER_AUDIT_SWEEP_INTERVAL_SECONDS plus the sweep deadline (5 s; two sweeps start at most that
//   far apart); SWEEP_AGE is SweepConfig.min_age; MAX_PENDING_AGE = SWEEP_AGE + SWEEP_INTERVAL is
//   INVARIANT_MAX_PENDING_AGE_SECONDS (SweepConfig::new: min_age = max age - interval - deadline).
//
// ## Fairness
// - None. The model has only safety properties. P-AUDIT-03 is checked in a bounded-response form:
//   the timing assumption above (a sweep at least each SWEEP_INTERVAL ticks) takes the place of
//   fairness.
//
// ## Scaled constants (FR-009)
// - Issues per run: MAX_ISSUES = retries_per_step + 1 (pr 3). issueRunToken has
//   SHORT_ACTIVITY_MAX_ATTEMPTS = 5 attempts, and each attempt can mint a token. Three issues show
//   a re-issue after a re-issue; the rules do not depend on the count.
// - Request limit: REQUEST_LIMIT 2 (BROKER_REQUEST_LIMIT, default 50). Two show "under", "at" and
//   "over" the limit.
// - Proxy requests: REQUESTS (pr 3, full 4), each with its own audit record. Three requests on a
//   limit of 2 reach the limit.
// - Sweeper: SWEEP_AGE 2 and SWEEP_INTERVAL 2 ticks (code: 835 s and 65 s). Two ticks per interval
//   show a record that a sweep misses by one tick and the next sweep ends; the rule
//   age <= SWEEP_AGE + SWEEP_INTERVAL does not depend on the values.
// - One run (RUNS 1). Each step reads and writes the tokens and records of one run only, so
//   runs do not interact; the protocol model has 3 runs.
//
// ## Checks (tools/verification/model_check.py)
// - quint-safety-run-tokens: P-TOKEN-01, P-TOKEN-02 with step `stepTokens` (issue, revoke,
//   expire, consume).
// - quint-safety-run-audit: P-AUDIT-01, P-AUDIT-02, P-AUDIT-03 with step `stepAudit` (the proxy
//   requests, their records, the clock, and the sweeper). Its token check has any outcome (ok, rejected_limit, rejected_token): the
//   audit rules do not depend on the token, so this covers each outcome of consume.
// - Reason: the product of both parts did not end in 3 minutes (measured 2026-12-11). The parts
//   share no variable, so each property is checked on the part that writes its variables.
// - `step` (both parts) is the step of simulation and conformance (User Story 2).
//
// ## Properties (tools/verification/properties.yaml)
// - P_TOKEN_01, P_TOKEN_02, P_AUDIT_01, P_AUDIT_02, P_AUDIT_03 (vals at the end).
// - P-AUDIT-03 (T095): the sweeper ends each pending record older than SWEEP_AGE, so with the
//   timing assumption no record is pending longer than MAX_PENDING_AGE ticks.
module run_tokens {
  // Run ids (one run, see the header).
  const RUNS: Set[str]
  // Token issues per run.
  const MAX_ISSUES: int
  // request_limit of each token.
  const REQUEST_LIMIT: int
  // Proxy requests (ids 1..REQUESTS).
  const REQUESTS: int

  type Token = { revoked: bool, expired: bool, count: int }
  // Ghost of P_TOKEN_02: the token of the last consume call before the call.
  type ConsumeProbe = { rid: str, n: int, before: Token }

  pure val NO_TOKEN: Token = { revoked: false, expired: false, count: 0 }
  pure val NO_PROBE: ConsumeProbe = { rid: "", n: 0, before: NO_TOKEN }
  pure val CHECK_OUTCOMES: Set[str] = Set("ok", "rejected_limit", "rejected_token")
  pure val COMPLETE_OUTCOMES: Set[str] = Set("forwarded", "upstream_error", "client_error")
  pure val FINAL_OUTCOMES: Set[str] =
    Set("forwarded", "upstream_error", "client_error", "rejected_token", "rejected_limit", "unknown_result")
  // Sweeper (ticks; header "Scaled constants"): a pending record older than SWEEP_AGE is ended at
  // the next sweep; sweeps are at most SWEEP_INTERVAL ticks apart.
  pure val SWEEP_AGE: int = 2
  pure val SWEEP_INTERVAL: int = 2
  // The configured age of P-AUDIT-03 (INVARIANT_MAX_PENDING_AGE_SECONDS).
  pure val MAX_PENDING_AGE: int = SWEEP_AGE + SWEEP_INTERVAL

  // ---- state of the code
  // run_tokens rows of each run, in issue order (token n of run r is tokens.get(r)[n - 1])
  var tokens: str -> List[Token]
  // the answer of the last consume_run_token call: ok | rejected_limit | rejected_token
  var consumed: str
  // proxy request phase: idle → checked (token ok) → pending (record written) → forwarded
  // (upstream call sent) → done. A rejected request goes to done with a final record.
  var requests: int -> str
  // credential_use_records: one record per request id; "" = no record
  var audit: int -> str
  // the age of each pending record in ticks (now() - `at`); 0 for a record that is not pending
  var ages: int -> int
  // ticks since the last sweep (the sweeper timer)
  var sinceSweep: int

  // ---- ghosts
  var lastAction: str
  // the first final outcome seen of each record (before a step)
  var seenOutcome: int -> str
  var consumeProbe: ConsumeProbe

  // ---- helpers
  pure def active(t: Token): bool = not(t.revoked)
  pure def valid(t: Token): bool = not(t.revoked) and not(t.expired)
  pure def revokeAll(ts: List[Token]): List[Token] =
    ts.foldl([], (acc, t) => acc.append(t.with("revoked", true)))
  pure def activeIn(ts: List[Token]): int = ts.foldl(0, (acc, t) => if (active(t)) acc + 1 else acc)

  action keepClock = all { ages' = ages, sinceSweep' = sinceSweep }
  action keepAudit = all { requests' = requests, audit' = audit, keepClock }
  action keepTokens = all { tokens' = tokens, consumed' = consumed }

  // ---- issue: tokens/mod.rs `store`: revoke_active.sql, then insert.sql, one transaction.
  // The partial unique index refuses the insert while the run has an active token.
  action issue(r: str): bool = {
    val revoked = revokeAll(tokens.get(r))
    all {
      tokens.get(r).length() < MAX_ISSUES,
      activeIn(revoked) == 0,
      tokens' = tokens.set(r, revoked.append(NO_TOKEN)),
      consumed' = consumed,
      keepAudit,
    }
  }

  // ---- revoke: DELETE /internal/v1/run-tokens/{runId} (revoke_active.sql, idempotent)
  action revoke(r: str): bool = all {
    tokens' = tokens.set(r, revokeAll(tokens.get(r))),
    consumed' = consumed,
    keepAudit,
  }

  // ---- expiry: expires_at passes
  action expire(r: str, n: int): bool = all {
    n <= tokens.get(r).length(),
    tokens' = tokens.set(r, tokens.get(r).replaceAt(n - 1, tokens.get(r)[n - 1].with("expired", true))),
    consumed' = consumed,
    keepAudit,
  }

  // ---- consume_run_token: one conditional UPDATE (count + 1 only for a valid token under its
  // limit); else a read tells rejected_limit from rejected_token.
  action consume(r: str, n: int): bool = {
    val t = tokens.get(r)[n - 1]
    val ok = valid(t) and t.count < REQUEST_LIMIT
    all {
      n <= tokens.get(r).length(),
      tokens' = if (ok) tokens.set(r, tokens.get(r).replaceAt(n - 1, t.with("count", t.count + 1)))
                else tokens,
      consumed' = if (ok) "ok" else if (valid(t)) "rejected_limit" else "rejected_token",
      keepAudit,
    }
  }

  // ---- proxy step 1 (proxy/mod.rs `handle`): the token check answers `outcome`. A rejection
  // writes its final record directly (insert_use_record.sql) and ends the request (403).
  action requestCheck(q: int, outcome: str): bool = all {
    requests.get(q) == "idle",
    requests' = requests.set(q, if (outcome == "ok") "checked" else "done"),
    audit' = if (outcome == "ok") audit else audit.set(q, outcome),
    keepTokens,
    keepClock,
  }

  // ---- proxy steps 1 and 2 as one step of the protocol model (run_lifecycle.qnt, T109): the sandbox sends request
  // q with token n of run r. consume_run_token answers (as `consume`); the request goes on (ok) or ends with its
  // final record (as `requestCheck`). The steps of this model keep them apart (the audit part has no tokens).
  action checkRequest(r: str, n: int, q: int): bool = {
    val t = tokens.get(r)[n - 1]
    val ok = valid(t) and t.count < REQUEST_LIMIT
    val outcome = if (ok) "ok" else if (valid(t)) "rejected_limit" else "rejected_token"
    all {
      1 <= n, n <= tokens.get(r).length(),
      requests.get(q) == "idle",
      tokens' = if (ok) tokens.set(r, tokens.get(r).replaceAt(n - 1, t.with("count", t.count + 1))) else tokens,
      consumed' = outcome,
      requests' = requests.set(q, if (ok) "checked" else "done"),
      audit' = if (ok) audit else audit.set(q, outcome),
      keepClock,
    }
  }

  // ---- proxy step 3: begin_use.sql writes the pending record before the upstream call.
  action beginUse(q: int): bool = all {
    requests.get(q) == "checked",
    audit' = audit.set(q, "pending"),
    requests' = requests.set(q, "pending"),
    keepTokens,
    keepClock,
  }

  // begin_use fails: 503, no upstream call.
  action beginUseFails(q: int): bool = all {
    requests.get(q) == "checked",
    requests' = requests.set(q, "done"),
    audit' = audit,
    keepTokens,
    keepClock,
  }

  // ---- proxy step 4: the upstream call with the credential.
  action forward(q: int): bool = all {
    requests.get(q) == "pending",
    requests' = requests.set(q, "forwarded"),
    audit' = audit,
    keepTokens,
    keepClock,
  }

  // ---- complete_use.sql: complete_credential_use(id, status, outcome). Only a pending record
  // changes. The proxy calls it once per forwarded request (it may fail; the record then stays
  // pending). The model lets any caller call it on any record at any time, as the database
  // function allows.
  action complete(q: int, outcome: str): bool = all {
    COMPLETE_OUTCOMES.contains(outcome),
    audit' = if (audit.get(q) == "pending") audit.set(q, outcome) else audit,
    requests' = if (requests.get(q) == "forwarded") requests.set(q, "done") else requests,
    // A final record has no age (state reduction: only a pending record ages).
    ages' = if (audit.get(q) == "pending") ages.set(q, 0) else ages,
    sinceSweep' = sinceSweep,
    keepTokens,
  }

  // ---- clock: one tick. Each pending record ages by 1. Timing assumption (header): the sweeper
  // timer sweeps before SWEEP_INTERVAL ticks pass.
  action tick: bool = all {
    sinceSweep < SWEEP_INTERVAL,
    ages' = 1.to(REQUESTS).mapBy(q => if (audit.get(q) == "pending") ages.get(q) + 1 else ages.get(q)),
    sinceSweep' = sinceSweep + 1,
    requests' = requests, audit' = audit,
    keepTokens,
  }

  // ---- sweep (sweep.rs `end_stale`, end_stale_credential_uses): one UPDATE ends each pending
  // record older than SWEEP_AGE (`at < now() - min_age`) with outcome unknown_result.
  action sweep: bool = all {
    audit' = 1.to(REQUESTS).mapBy(q =>
      if (audit.get(q) == "pending" and ages.get(q) > SWEEP_AGE) "unknown_result" else audit.get(q)),
    sinceSweep' = 0,
    ages' = 1.to(REQUESTS).mapBy(q =>
      if (audit.get(q) == "pending" and ages.get(q) > SWEEP_AGE) 0 else ages.get(q)),
    requests' = requests,
    keepTokens,
  }

  // ---- ghosts
  action track(name: str, r: str, n: int): bool = all {
    lastAction' = name,
    consumeProbe' = if (name == "consume") { rid: r, n: n, before: tokens.get(r)[n - 1] } else NO_PROBE,
  }

  action ghost = all {
    seenOutcome' = 1.to(REQUESTS).mapBy(q =>
      if (seenOutcome.get(q) == "" and FINAL_OUTCOMES.contains(audit.get(q))) audit.get(q)
      else seenOutcome.get(q)),
  }

  // ---- steps with their nondeterministic choices (the conformance driver uses these names)
  action issueStep = nondet r = RUNS.oneOf() all { issue(r), track("issue", r, 0) }
  action revokeStep = nondet r = RUNS.oneOf() all { revoke(r), track("revoke", r, 0) }
  action expireStep = nondet r = RUNS.oneOf() nondet n = 1.to(MAX_ISSUES).oneOf()
    all { expire(r, n), track("expire", r, n) }
  action consumeStep = nondet r = RUNS.oneOf() nondet n = 1.to(MAX_ISSUES).oneOf()
    all { consume(r, n), track("consume", r, n) }
  action requestCheckStep = nondet q = 1.to(REQUESTS).oneOf() nondet o = CHECK_OUTCOMES.oneOf()
    all { requestCheck(q, o), track("requestCheck", "", 0) }
  action beginUseStep = nondet q = 1.to(REQUESTS).oneOf() all { beginUse(q), track("beginUse", "", 0) }
  action beginUseFailsStep = nondet q = 1.to(REQUESTS).oneOf()
    all { beginUseFails(q), track("beginUseFails", "", 0) }
  action forwardStep = nondet q = 1.to(REQUESTS).oneOf() all { forward(q), track("forward", "", 0) }
  action completeStep = nondet q = 1.to(REQUESTS).oneOf() nondet o = COMPLETE_OUTCOMES.oneOf()
    all { complete(q, o), track("complete", "", 0) }
  action tickStep = all { tick, track("tick", "", 0) }
  action sweepStep = all { sweep, track("sweep", "", 0) }

  // Ghosts unchanged (the protocol model checks no property that reads them).
  action keepGhosts = all {
    lastAction' = lastAction, seenOutcome' = seenOutcome, consumeProbe' = consumeProbe,
  }

  // No change (the protocol model uses it in steps of other components).
  action stutter = all {
    keepTokens, keepAudit, lastAction' = lastAction, seenOutcome' = seenOutcome,
    consumeProbe' = consumeProbe,
  }

  action init = all {
    tokens' = RUNS.mapBy(_ => []),
    consumed' = "",
    requests' = 1.to(REQUESTS).mapBy(_ => "idle"),
    audit' = 1.to(REQUESTS).mapBy(_ => ""),
    ages' = 1.to(REQUESTS).mapBy(_ => 0),
    sinceSweep' = 0,
    lastAction' = "init",
    seenOutcome' = 1.to(REQUESTS).mapBy(_ => ""),
    consumeProbe' = NO_PROBE,
  }

  action stepTokens = all { any { issueStep, revokeStep, expireStep, consumeStep }, ghost }

  action stepAudit = all {
    any { requestCheckStep, beginUseStep, beginUseFailsStep, forwardStep, completeStep, tickStep, sweepStep },
    ghost,
  }

  action step = all {
    any {
      issueStep, revokeStep, expireStep, consumeStep,
      requestCheckStep, beginUseStep, beginUseFailsStep, forwardStep, completeStep, tickStep, sweepStep,
    },
    ghost,
  }

  // ---- properties (tools/verification/properties.yaml)
  // P-TOKEN-01: one run has at most one active token (revoked_at IS NULL).
  // Source: specs/001-tracer-bullet/data-model.md#runtoken-owner-credential-broker
  val P_TOKEN_01 = RUNS.forall(r => activeIn(tokens.get(r)) <= 1)

  // P-TOKEN-02: a token never allows more requests than its limit; a revoked or expired token
  // allows none. Each `ok` counts the token once.
  // Source: specs/001-tracer-bullet/data-model.md#runtoken-owner-credential-broker
  val P_TOKEN_02 = and {
    RUNS.forall(r => tokens.get(r).foldl(true, (acc, t) => acc and t.count <= REQUEST_LIMIT)),
    consumeProbe.rid != "" implies {
      val before = consumeProbe.before
      val after = tokens.get(consumeProbe.rid)[consumeProbe.n - 1]
      if (consumed == "ok")
        valid(before) and before.count < REQUEST_LIMIT and after.count == before.count + 1
      else after.count == before.count
    },
  }

  // P-AUDIT-01: each forwarded request has an audit record, written before the forward.
  // (Checked in the state of the forward: a later record does not help.)
  // Source: specs/001-tracer-bullet/data-model.md#credentialuserecord-owner-credential-broker--audit-fr-014
  val P_AUDIT_01 = 1.to(REQUESTS).forall(q => requests.get(q) == "forwarded" implies audit.get(q) != "")

  // P-AUDIT-02: a final audit outcome never changes.
  // Source: specs/001-tracer-bullet/data-model.md#credentialuserecord-owner-credential-broker--audit-fr-014
  val P_AUDIT_02 = 1.to(REQUESTS).forall(q =>
    seenOutcome.get(q) != "" implies audit.get(q) == seenOutcome.get(q))

  // P-AUDIT-03: no audit record stays pending longer than the configured age.
  // Source: specs/001-tracer-bullet/data-model.md#credentialuserecord-owner-credential-broker--audit-fr-014
  val P_AUDIT_03 = 1.to(REQUESTS).forall(q => audit.get(q) == "pending" implies ages.get(q) <= MAX_PENDING_AGE)

  val inv = and { P_TOKEN_01, P_TOKEN_02, P_AUDIT_01, P_AUDIT_02, P_AUDIT_03 }
}
