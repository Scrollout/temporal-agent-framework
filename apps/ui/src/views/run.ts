// Run view (US1, FR-003, FR-006).
// DOM contract (tests/run.test.ts, tests/e2e/): the prompt, the state in role="status", the
// streamed text in role="log", the failure reason in role="alert", and a link "Start a new run"
// to "#/" (the start form; messages tell the user to start a new run, T122).
// Live output comes from GET {baseUrl}/v1/runs/{id}/events (SSE, research R5, R7a).
import { isProblem, type RunsClient } from "../api/client.js";

// The part of EventSource the view uses. Tests pass a fake; the app passes `new EventSource(url)`.
export interface EventSourceLike {
  addEventListener(type: string, listener: (event: MessageEvent<string>) => void): void;
  close(): void;
  // 0 CONNECTING, 1 OPEN, 2 CLOSED (the EventSource values).
  readonly readyState: number;
}

export interface RunViewDeps {
  client: Pick<RunsClient, "get">;
  baseUrl: string;
  openEvents: (url: string) => EventSourceLike;
}

export interface RunViewHandle {
  dispose(): void;
}

const EVENT_SOURCE_CLOSED = 2;
const FINAL_STATES = new Set(["completed", "stopped", "failed"]);

function parse(event: MessageEvent<string>): Map<string, unknown> | undefined {
  try {
    const value: unknown = JSON.parse(event.data);
    if (typeof value !== "object" || value === null) return undefined;
    return new Map(Object.entries(value));
  } catch {
    return undefined;
  }
}

export function mountRunView(root: HTMLElement, runId: string, deps: RunViewDeps): RunViewHandle {
  const prompt = document.createElement("p");
  const status = document.createElement("p");
  status.setAttribute("role", "status");
  const log = document.createElement("pre");
  log.setAttribute("role", "log");
  const alert = document.createElement("p");
  alert.setAttribute("role", "alert");
  const newRun = document.createElement("a");
  newRun.href = "#/";
  newRun.textContent = "Start a new run";
  root.replaceChildren(prompt, status, log, alert, newRun);

  let disposed = false;
  let lastSeq = 0;
  let source: EventSourceLike | undefined;
  let ended = false;

  const close = (): void => {
    source?.close();
  };

  const follow = (): void => {
    const es = deps.openEvents(`${deps.baseUrl}/v1/runs/${encodeURIComponent(runId)}/events`);
    source = es;
    es.addEventListener("chunk", (event) => {
      const data = parse(event);
      if (data === undefined) return;
      const seq = Number(data.get("seq"));
      const text = data.get("text");
      if (!Number.isFinite(seq) || typeof text !== "string" || seq <= lastSeq) return;
      lastSeq = seq;
      log.append(document.createTextNode(text));
    });
    es.addEventListener("state", (event) => {
      const data = parse(event);
      const state = data?.get("state");
      if (typeof state !== "string") return;
      status.textContent = state;
      const reason = data?.get("failureReason");
      alert.textContent = state === "failed" && typeof reason === "string" ? reason : "";
      if (FINAL_STATES.has(state)) {
        ended = true;
        close();
      }
    });
    // The browser reconnects by itself while readyState is CONNECTING. CLOSED means it gave up
    // (e.g. 404): tell the user, unless the run already ended.
    es.addEventListener("error", () => {
      if (ended || disposed || es.readyState !== EVENT_SOURCE_CLOSED) return;
      alert.textContent = "The live output stopped before the run ended. Reload to try again.";
    });
  };

  void deps.client.get(runId).then(
    (result) => {
      if (disposed) return;
      if (isProblem(result)) {
        alert.textContent = result.detail ?? result.title;
        return;
      }
      prompt.textContent = result.prompt;
      status.textContent = result.state;
      follow();
    },
    () => {
      if (!disposed) alert.textContent = "Cannot reach the server. Reload to try again.";
    },
  );

  return {
    dispose(): void {
      disposed = true;
      close();
    },
  };
}
