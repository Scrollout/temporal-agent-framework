import { RunsClient, type Problem } from "./gen/index.js";

export * from "./gen/index.js";

type RunsClientOptions = NonNullable<ConstructorParameters<typeof RunsClient>[1]>;

// Typed client for the control API. The caller gives the base URL; there is no default.
// Retries are off by default (maxRetries 0): the runtime retries POST on 5xx, which could
// double-submit POST /v1/runs. Options can override it; do that only for idempotent reads.
// `events` is not streamed (it returns the body as a string). Use EventSource for
// /v1/runs/{id}/events.
export function createApiClient(baseUrl: string, options: RunsClientOptions = {}): RunsClient {
  // The runtime refuses a plain-http URL unless told otherwise. In-cluster and dev base URLs are
  // plain http (TLS ends at the edge, if there is one), so a plain-http base URL is allowed.
  return new RunsClient(baseUrl, {
    allowInsecureConnection: baseUrl.startsWith("http://"),
    ...options,
    retryOptions: { ...options.retryOptions, maxRetries: 0 },
  });
}

// Declared error responses (4xx, and 500 of stop) are returned, not thrown, as `T | Problem`. There is no discriminant.
export function isProblem(value: unknown): value is Problem {
  return (
    typeof value === "object" &&
    value !== null &&
    "type" in value &&
    typeof value.type === "string" &&
    "title" in value &&
    typeof value.title === "string" &&
    "status" in value &&
    typeof value.status === "number"
  );
}
