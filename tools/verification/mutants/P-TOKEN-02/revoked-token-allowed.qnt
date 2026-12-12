// Seeded defect of P-TOKEN-02 (FR-015). `task verify:mutants` checks that its check fails.
// property: P-TOKEN-02
// check: quint-safety-run-tokens
// model: services/credential-broker/verification/run_tokens.qnt
// overrides: consume
// step: stepTokens
// Defect: consume_run_token has no `revoked_at IS NULL` in its UPDATE: a revoked token still counts and passes.
module revoked_token_allowed {
  const RUNS: Set[str]
  const MAX_ISSUES: int
  const REQUEST_LIMIT: int
  const REQUESTS: int
  import run_tokens(RUNS = RUNS, MAX_ISSUES = MAX_ISSUES, REQUEST_LIMIT = REQUEST_LIMIT, REQUESTS = REQUESTS) as S from "../../../../services/credential-broker/verification/run_tokens"

  // consume that ignores the revoke.
  action mutant(r: str, n: int): bool = {
    val t = S::tokens.get(r)[n - 1]
    val ok = not(t.expired) and t.count < REQUEST_LIMIT
    all {
      n <= S::tokens.get(r).length(),
      S::tokens' = if (ok) S::tokens.set(r, S::tokens.get(r).replaceAt(n - 1, t.with("count", t.count + 1))) else S::tokens,
      S::consumed' = if (ok) "ok" else if (S::valid(t)) "rejected_limit" else "rejected_token",
      S::requests' = S::requests, S::audit' = S::audit, S::keepClock,
    }
  }

  action init = S::init
  action stepTokens = all {
    any {
      S::issueStep,
      S::revokeStep,
      S::expireStep,
      nondet r = RUNS.oneOf() nondet n = 1.to(MAX_ISSUES).oneOf() all { mutant(r, n), S::track("consume", r, n) },
    },
    S::ghost,
  }
  val P_TOKEN_02 = S::P_TOKEN_02
}
