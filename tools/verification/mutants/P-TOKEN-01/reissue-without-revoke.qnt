// Seeded defect of P-TOKEN-01 (FR-015). `task verify:mutants` checks that its check fails.
// property: P-TOKEN-01
// check: quint-safety-run-tokens
// model: services/credential-broker/verification/run_tokens.qnt
// overrides: issue
// step: stepTokens
// Defect: tokens/mod.rs `store` inserts the new token without revoke_active.sql, and the migration has no
// partial unique index on active tokens: a re-issue leaves the old token active.
module reissue_without_revoke {
  const RUNS: Set[str]
  const MAX_ISSUES: int
  const REQUEST_LIMIT: int
  const REQUESTS: int
  import run_tokens(RUNS = RUNS, MAX_ISSUES = MAX_ISSUES, REQUEST_LIMIT = REQUEST_LIMIT, REQUESTS = REQUESTS) as S from "../../../../services/credential-broker/verification/run_tokens"

  // issue without the revoke and without the unique index guard.
  action mutant(r: str): bool = all {
    S::tokens.get(r).length() < MAX_ISSUES,
    S::tokens' = S::tokens.set(r, S::tokens.get(r).append(S::NO_TOKEN)),
    S::consumed' = S::consumed,
    S::requests' = S::requests, S::audit' = S::audit, S::keepClock,
  }

  action init = S::init
  action stepTokens = all {
    any {
      nondet r = RUNS.oneOf() all { mutant(r), S::track("issue", r, 0) },
      S::revokeStep,
      S::expireStep,
      S::consumeStep,
    },
    S::ghost,
  }
  val P_TOKEN_01 = S::P_TOKEN_01
}
