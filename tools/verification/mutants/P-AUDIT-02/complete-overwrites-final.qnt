// Seeded defect of P-AUDIT-02 (FR-015). `task verify:mutants` checks that its check fails.
// property: P-AUDIT-02
// check: quint-safety-run-audit
// model: services/credential-broker/verification/run_tokens.qnt
// overrides: complete
// step: stepAudit
// Defect: complete_credential_use updates without `AND r.outcome = 'pending'`: a second call changes a
// final outcome.
module complete_overwrites_final {
  const RUNS: Set[str]
  const MAX_ISSUES: int
  const REQUEST_LIMIT: int
  const REQUESTS: int
  import run_tokens(RUNS = RUNS, MAX_ISSUES = MAX_ISSUES, REQUEST_LIMIT = REQUEST_LIMIT, REQUESTS = REQUESTS) as S from "../../../../services/credential-broker/verification/run_tokens"

  // complete without the pending condition.
  action mutant(q: int, outcome: str): bool = all {
    S::audit.get(q) != "",
    S::audit' = S::audit.set(q, outcome),
    S::requests' = if (S::requests.get(q) == "forwarded") S::requests.set(q, "done") else S::requests,
    S::tokens' = S::tokens, S::consumed' = S::consumed, S::keepClock,
  }

  action init = S::init
  action stepAudit = all {
    any {
      S::requestCheckStep,
      S::beginUseStep,
      S::beginUseFailsStep,
      S::forwardStep,
      nondet q = 1.to(REQUESTS).oneOf() nondet o = S::COMPLETE_OUTCOMES.oneOf() all { mutant(q, o), S::track("complete", "", 0) },
      S::tickStep,
      S::sweepStep,
    },
    S::ghost,
  }
  val P_AUDIT_02 = S::P_AUDIT_02
}
