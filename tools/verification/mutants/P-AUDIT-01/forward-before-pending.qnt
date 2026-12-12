// Seeded defect of P-AUDIT-01 (FR-015). `task verify:mutants` checks that its check fails.
// property: P-AUDIT-01
// check: quint-safety-run-audit
// model: services/credential-broker/verification/run_tokens.qnt
// overrides: forward
// step: stepAudit
// Defect: proxy/mod.rs sends the upstream request before begin_use: a request is forwarded with no record
// (the record is written later, or never if the broker stops).
module forward_before_pending {
  const RUNS: Set[str]
  const MAX_ISSUES: int
  const REQUEST_LIMIT: int
  const REQUESTS: int
  import run_tokens(RUNS = RUNS, MAX_ISSUES = MAX_ISSUES, REQUEST_LIMIT = REQUEST_LIMIT, REQUESTS = REQUESTS) as S from "../../../../services/credential-broker/verification/run_tokens"

  // forward right after the token check, then the record.
  action mutant(q: int): bool = all {
    Set("checked", "pending").contains(S::requests.get(q)),
    S::requests' = S::requests.set(q, "forwarded"),
    S::audit' = S::audit,
    S::tokens' = S::tokens, S::consumed' = S::consumed, S::keepClock,
  }

  action init = S::init
  action stepAudit = all {
    any {
      S::requestCheckStep,
      S::beginUseStep,
      S::beginUseFailsStep,
      nondet q = 1.to(REQUESTS).oneOf() all { mutant(q), S::track("forward", "", 0) },
      S::completeStep,
      S::tickStep,
      S::sweepStep,
    },
    S::ghost,
  }
  val P_AUDIT_01 = S::P_AUDIT_01
}
