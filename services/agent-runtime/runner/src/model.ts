// One streamed model request through the broker. Messages API, no tools, x-api-key only.
// Limits (contract section 4): retries on 429/529 only, within maxRequests and retryWindowMs.
// The answer has no time limit: it ends if no stream data arrives for idleMs. Its length is capped
// at maxAnswerTokens; a cut answer ends in an error.
import Anthropic, { APIConnectionError, APIError } from "@anthropic-ai/sdk";
import { emit } from "./emit.ts";

export interface Limits {
  /** Model requests in total, retries on 429/529 included. */
  maxRequests: number;
  /** Time limit for retries on 429/529. */
  retryWindowMs: number;
  /** Time limit for the response headers of one request. The SDK does not apply it to the body. */
  requestTimeoutMs: number;
  /** Time limit with no stream data; a stalled stream then ends in an error. */
  idleMs: number;
  /** Answer-token cap of both backends. */
  maxAnswerTokens: number;
}

/** Contract section 4 defaults. Production values come from the environment (config.ts). */
export const LIMITS: Limits = {
  maxRequests: 5,
  retryWindowMs: 40_000,
  requestTimeoutMs: 30_000,
  idleMs: 60_000,
  maxAnswerTokens: 8192,
};
const MAX_BACKOFF_MS = 8_000;

export class RunnerError extends Error {}

export interface ModelOptions {
  baseUrl: string;
  apiKey: string;
  model: string;
  prompt: string;
  /** agent_sdk only: writable directory for Claude Code state. */
  stateDir?: string;
  /** Limits from the environment; tests inject shorter ones. Unset values use LIMITS. */
  limits?: Partial<Limits>;
  /** Aborts the model request, e.g. on SIGTERM (main.ts). */
  signal?: AbortSignal;
}

export function limitsOf(opts: ModelOptions): Limits {
  return { ...LIMITS, ...opts.limits };
}

/** Calls onIdle if touch() is not called for ms. */
export function idleWatch(ms: number, onIdle: () => void): { touch: () => void; stop: () => void } {
  let timer = setTimeout(onIdle, ms);
  return {
    touch: () => {
      clearTimeout(timer);
      timer = setTimeout(onIdle, ms);
    },
    stop: () => clearTimeout(timer),
  };
}

/** Reason for an answer cut at the answer-token cap. */
export function maxTokensReason(tokens: number): string {
  return `The answer reached the maximum length of ${tokens} tokens.`;
}

export function idleReason(ms: number): string {
  return `model stream stalled: no data from the model for ${Math.round(ms / 1000)} s`;
}

function sleep(ms: number): Promise<void> {
  return new Promise((r) => setTimeout(r, ms));
}

function backoffMs(attempt: number, retryAfter: string | null | undefined): number {
  const seconds = Number(retryAfter);
  if (retryAfter !== null && retryAfter !== undefined && retryAfter !== "" && seconds >= 0) {
    return Math.min(seconds * 1000, MAX_BACKOFF_MS);
  }
  return Math.min(1000 * 2 ** (attempt - 1), MAX_BACKOFF_MS);
}

/** Maps a failure to a readable reason. Never includes the request, headers or the key. */
export function describeError(e: unknown): string {
  if (e instanceof APIError && typeof e.status === "number") {
    if (e.status === 401 || e.status === 403) {
      return "model credential rejected (HTTP 401): renew the credential and start a new run";
    }
    if (e.status === 429 || e.status === 529) {
      return `model rate limit or overload (HTTP ${e.status}) persisted after retries: try again later`;
    }
    return `model request failed (HTTP ${e.status})`;
  }
  if (e instanceof APIConnectionError) {
    return "upstream unreachable: the credential broker did not answer";
  }
  return "model request failed";
}

function retryable(e: unknown): boolean {
  return e instanceof APIError && (e.status === 429 || e.status === 529);
}

export async function streamAnswer(opts: ModelOptions): Promise<void> {
  const limits = limitsOf(opts);
  const client = new Anthropic({
    baseURL: opts.baseUrl,
    // SDK 1.18 sends an apiKey as `Authorization: Bearer`; the broker contract needs `x-api-key`.
    apiKey: null,
    authToken: null,
    defaultHeaders: { "x-api-key": opts.apiKey },
    maxRetries: 0,
    timeout: limits.requestTimeoutMs,
  });
  const started = Date.now();
  for (let attempt = 1; ; attempt++) {
    let seq = 0;
    const abort = new AbortController();
    const onStop = (): void => abort.abort();
    opts.signal?.addEventListener("abort", onStop, { once: true });
    let stalled = false;
    const idle = idleWatch(limits.idleMs, () => {
      stalled = true;
      abort.abort();
    });
    try {
      const stream = client.messages.stream(
        {
          model: opts.model,
          max_tokens: limits.maxAnswerTokens,
          messages: [{ role: "user", content: opts.prompt }],
        },
        { signal: abort.signal },
      );
      let cut = false;
      for await (const ev of stream) {
        idle.touch();
        if (ev.type === "content_block_delta" && ev.delta.type === "text_delta") {
          seq += 1;
          emit({ type: "chunk", seq, text: ev.delta.text });
        } else if (ev.type === "message_delta" && ev.delta.stop_reason === "max_tokens") {
          cut = true;
        }
      }
      if (cut) throw new RunnerError(maxTokensReason(limits.maxAnswerTokens));
      return;
    } catch (e) {
      idle.stop();
      if (e instanceof RunnerError) throw e;
      if (stalled) {
        console.error("model request failed: stream stalled");
        throw new RunnerError(idleReason(limits.idleMs));
      }
      const headers: unknown = e instanceof APIError ? e.headers : undefined;
      const retryAfter = headers instanceof Headers ? headers.get("retry-after") : null;
      const wait = backoffMs(attempt, retryAfter);
      const canRetry =
        seq === 0 &&
        retryable(e) &&
        attempt < limits.maxRequests &&
        Date.now() - started + wait < limits.retryWindowMs;
      if (!canRetry) {
        console.error(`model request failed: ${e instanceof Error ? e.name : "unknown error"}`);
        throw new RunnerError(describeError(e));
      }
      await sleep(wait);
    } finally {
      idle.stop();
      opts.signal?.removeEventListener("abort", onStop);
    }
  }
}
