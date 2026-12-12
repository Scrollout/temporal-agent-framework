// Seeded defect of P-AUDIT-03 (FR-015, T095). `task verify:mutants` checks that its check fails.
// property: P-AUDIT-03
// check: quint-safety-run-audit
// model: services/credential-broker/verification/run_tokens.qnt
// overrides: sweep
// step: stepAudit
// Defect: the sweeper uses the configured age itself as its sweep age (SweepConfig::new without
// `- interval - deadline`): a record that a sweep misses stays pending up to one interval longer.
module sweep_at_max_age {
  const RUNS: Set[str]
  const MAX_ISSUES: int
  const REQUEST_LIMIT: int
  const REQUESTS: int
  import run_tokens(RUNS = RUNS, MAX_ISSUES = MAX_ISSUES, REQUEST_LIMIT = REQUEST_LIMIT, REQUESTS = REQUESTS) as S from "../../../../services/credential-broker/verification/run_tokens"

  // sweep with the sweep age MAX_PENDING_AGE in place of SWEEP_AGE.
  action mutant: bool = all {
    S::audit' = 1.to(REQUESTS).mapBy(q =>
      if (S::audit.get(q) == "pending" and S::ages.get(q) > S::MAX_PENDING_AGE) "unknown_result" else S::audit.get(q)),
    S::sinceSweep' = 0,
    S::ages' = S::ages, S::requests' = S::requests,
    S::tokens' = S::tokens, S::consumed' = S::consumed,
  }

  action init = S::init
  action stepAudit = all {
    any {
      S::requestCheckStep,
      S::beginUseStep,
      S::beginUseFailsStep,
      S::forwardStep,
      S::completeStep,
      S::tickStep,
      all { mutant, S::track("sweep", "", 0) },
    },
    S::ghost,
  }
  val P_AUDIT_03 = S::P_AUDIT_03
}
