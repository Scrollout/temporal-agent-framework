import { RunsClient, type Problem } from "./gen/index.js";

export * from "./gen/index.js";

type RunsClientOptions = NonNullable<ConstructorParameters<typeof RunsClient>[1]>;

// Typed client for the control API. The caller gives the base URL; there is no default.
// Retries are off by default (maxRetries 0): the runtime retries POST on 5xx, which could
// double-submit POST /v1/runs. Options can override it; do that only for idempotent reads.
// `events` is not streamed (it returns the body as a string). Use EventSource for
// /v1/runs/{id}/events.
export function createApiClient(baseUrl: string, options: RunsClientOptions = {}): RunsClient {
  ensureRandomUUID(globalThis.crypto);
  // The runtime refuses a plain-http URL unless told otherwise. In-cluster and dev base URLs are
  // plain http (TLS ends at the edge, if there is one), so a plain-http base URL is allowed.
  return new RunsClient(baseUrl, {
    allowInsecureConnection: baseUrl.startsWith("http://"),
    ...options,
    retryOptions: { ...options.retryOptions, maxRetries: 0 },
  });
}

// Declared error responses (4xx and 500) are returned, not thrown, as `T | Problem`. There is no discriminant.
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

// The runtime gives each request an ID with crypto.randomUUID(). Browsers expose randomUUID only in
// secure contexts (https or localhost), so a UI served over plain http on a network address (the
// test edge) failed every call before sending it. getRandomValues exists in every context. The
// request ID is a correlation value, not a secret.
export function ensureRandomUUID(
  cryptoObj: Pick<Crypto, "getRandomValues"> & Partial<Pick<Crypto, "randomUUID">>,
): void {
  if (typeof cryptoObj.randomUUID === "function") return;
  cryptoObj.randomUUID = () => {
    const b = cryptoObj.getRandomValues(new Uint8Array(16));
    b[6] = ((b[6] ?? 0) & 0x0f) | 0x40; // version 4
    b[8] = ((b[8] ?? 0) & 0x3f) | 0x80; // variant 10
    const h = Array.from(b, (x) => x.toString(16).padStart(2, "0")).join("");
    return `${h.slice(0, 8)}-${h.slice(8, 12)}-${h.slice(12, 16)}-${h.slice(16, 20)}-${h.slice(20)}`;
  };
}
