// One streamed model request through the broker. Messages API, no tools, x-api-key only.
// Retries: on 429/529 at most MAX_REQUESTS requests in total and MAX_TOTAL_MS (contract section 4).
import Anthropic, { APIConnectionError, APIError } from "@anthropic-ai/sdk";
import { emit } from "./emit.ts";

export const MAX_REQUESTS = 5;
export const MAX_TOTAL_MS = 40_000;
const REQUEST_TIMEOUT_MS = 30_000;
const MAX_TOKENS = 1024;
const MAX_BACKOFF_MS = 8_000;

export class RunnerError extends Error {}

export interface ModelOptions {
  baseUrl: string;
  apiKey: string;
  model: string;
  prompt: string;
  /** agent_sdk only: writable directory for Claude Code state. */
  stateDir?: string;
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
  const client = new Anthropic({
    baseURL: opts.baseUrl,
    // SDK 1.18 sends an apiKey as `Authorization: Bearer`; the broker contract needs `x-api-key`.
    apiKey: null,
    authToken: null,
    defaultHeaders: { "x-api-key": opts.apiKey },
    maxRetries: 0,
    timeout: REQUEST_TIMEOUT_MS,
  });
  const started = Date.now();
  for (let attempt = 1; ; attempt++) {
    let seq = 0;
    try {
      const stream = client.messages.stream({
        model: opts.model,
        max_tokens: MAX_TOKENS,
        messages: [{ role: "user", content: opts.prompt }],
      });
      for await (const ev of stream) {
        if (ev.type === "content_block_delta" && ev.delta.type === "text_delta") {
          seq += 1;
          emit({ type: "chunk", seq, text: ev.delta.text });
        }
      }
      return;
    } catch (e) {
      const headers: unknown = e instanceof APIError ? e.headers : undefined;
      const retryAfter = headers instanceof Headers ? headers.get("retry-after") : null;
      const wait = backoffMs(attempt, retryAfter);
      const canRetry =
        seq === 0 &&
        retryable(e) &&
        attempt < MAX_REQUESTS &&
        Date.now() - started + wait < MAX_TOTAL_MS;
      if (!canRetry) {
        console.error(`model request failed: ${e instanceof Error ? e.name : "unknown error"}`);
        throw new RunnerError(describeError(e));
      }
      await sleep(wait);
    }
  }
}
