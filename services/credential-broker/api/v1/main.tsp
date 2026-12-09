// Token API v1 of credential-broker. Caller: agent-runtime (internal network only).
// The agent-runtime client is generated from the emitted openapi.yaml (progenitor).
// The model proxy (any other path, forwarded upstream) is NOT modeled here: it is a catch-all
// passthrough that the Anthropic clients in the sandbox call. See README.md.
import "@typespec/http";

using Http;

@service(#{ title: "Credential Broker Token API" })
@route("/internal/v1/run-tokens")
namespace CredentialBroker.V1;

@doc("Run token: `rtk_` prefix, then base64url characters (no padding), at least 32 characters in total.")
@pattern("^rtk_[A-Za-z0-9_-]+$")
@minLength(32)
scalar RunToken extends string;

@doc("Identifier of the run. Not blank, at most 256 bytes.")
@minLength(1)
@maxLength(256)
scalar RunId extends string;

model IssueRunTokenRequest {
  runId: RunId;
}

model IssuedRunToken {
  token: RunToken;
  @doc("UTC expiry time.") expiresAt: utcDateTime;
}

@doc("Problem details (RFC 9457 shape). Holds no token, credential or SQL error text.")
@error
model Problem {
  title: string;
  status: int32;
}

model ProblemResponse<Code extends int32> {
  @statusCode _: Code;
  @header contentType: "application/problem+json";
  @body problem: Problem;
}

interface RunTokens {
  @summary("Issue a run token")
  @doc("If the run has an active token, the broker revokes it and stores the new one in one transaction. A retried call succeeds.")
  @post issue(@body body: IssueRunTokenRequest): {
    @statusCode _: 201;
    @body issued: IssuedRunToken;
  } | ProblemResponse<400> // body is not valid JSON of this shape, or runId is blank or too long
    | ProblemResponse<409> // a concurrent issue for the same run won the race; retry
    | ProblemResponse<500>; // token generation or database failure

  @summary("Revoke the active run token")
  @doc("Idempotent: 204 also if the run has no active token.")
  @delete @route("/{runId}") revoke(@path runId: RunId): {
    @statusCode _: 204;
  } | ProblemResponse<400> // runId is blank or too long
    | ProblemResponse<500>; // database failure
}
