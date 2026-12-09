// Run view (US1, FR-003, FR-006). Test-first stub (T047); T056 implements it.
// DOM contract (tests/run.test.ts, tests/e2e/): the prompt, the state in role="status", the
// streamed text in role="log", the failure reason in role="alert".
// Live output comes from GET {baseUrl}/v1/runs/{id}/events (SSE, research R5, R7a).
import type { RunsClient } from "../api/client.js";

// The part of EventSource the view uses. Tests pass a fake; the app passes `new EventSource(url)`.
export interface EventSourceLike {
  addEventListener(type: string, listener: (event: MessageEvent<string>) => void): void;
  close(): void;
}

export interface RunViewDeps {
  client: Pick<RunsClient, "get">;
  baseUrl: string;
  openEvents: (url: string) => EventSourceLike;
}

export interface RunViewHandle {
  dispose(): void;
}

export function mountRunView(
  _root: HTMLElement,
  _runId: string,
  _deps: RunViewDeps,
): RunViewHandle {
  throw new Error("not implemented: run view (T056)");
}
