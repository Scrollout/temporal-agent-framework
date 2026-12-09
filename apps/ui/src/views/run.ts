// Run view (US1, US2, FR-003, FR-004, FR-005, FR-006).
// DOM contract (tests/run.test.ts, tests/e2e/): the prompt, the state in role="status", the
// streamed text in role="log", the failure reason and messages in role="alert", a button "Stop",
// and a link "Start a new run" to "#/" (the start form; messages tell the user to start a new
// run, T122).
// Live output comes from GET {baseUrl}/v1/runs/{id}/events (SSE, research R5, R7a).
// Stop sends POST {baseUrl}/v1/runs/{id}/stop (idempotent, returns the current Run). The view
// shows the final state from the stream, not from the stop response: the stream delivers the text
// stored before the stop first, so no text is lost. If the stream is gone: the response state is
// shown.
// Stop answers like `cli stop` (FR-008, edge case "stop twice", T140): "The run already ended. Its
// state does not change." only for `completed` or `failed`; for `stopped` only the state shows.
// After the view shows a final state, Stop sends no request: a final state does not change.
import { isProblem, RunState, type RunsClient } from "../api/client.js";

// The part of EventSource the view uses. Tests pass a fake; the app passes `new EventSource(url)`.
export interface EventSourceLike {
  addEventListener(type: string, listener: (event: MessageEvent<string>) => void): void;
  close(): void;
  // 0 CONNECTING, 1 OPEN, 2 CLOSED (the EventSource values).
  readonly readyState: number;
}

export interface RunViewDeps {
  client: Pick<RunsClient, "get" | "stop">;
  baseUrl: string;
  openEvents: (url: string) => EventSourceLike;
}

export interface RunViewHandle {
  dispose(): void;
}

const EVENT_SOURCE_CLOSED = 2;
const FINAL_STATES = new Set(["completed", "stopped", "failed"]);
const ALREADY_ENDED = "The run already ended. Its state does not change.";
// States for which a stop says ALREADY_ENDED, as `cli stop` does; `stopped` shows only the state.
const ALREADY_ENDED_STATES = new Set<string>([RunState.Completed, RunState.Failed]);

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
  const stop = document.createElement("button");
  stop.type = "button";
  stop.textContent = "Stop";
  stop.disabled = true;
  const newRun = document.createElement("a");
  newRun.href = "#/";
  newRun.textContent = "Start a new run";
  root.replaceChildren(prompt, status, log, alert, stop, newRun);

  let disposed = false;
  let lastSeq = 0;
  let source: EventSourceLike | undefined;
  let ended = false;
  // The final state the view shows; set together with `ended`.
  let finalState = "";
  let streamLost = false;
  let stopping = false;
  // A message from the stop action; it stays next to the failure reason.
  let notice = "";
  let failureReason = "";

  const close = (): void => {
    source?.close();
  };

  const showAlert = (): void => {
    alert.textContent = [notice, failureReason].filter((m) => m !== "").join(" ");
  };

  const showState = (state: string, reason: unknown): void => {
    status.textContent = state;
    failureReason = state === "failed" && typeof reason === "string" ? reason : "";
    showAlert();
    if (FINAL_STATES.has(state)) {
      ended = true;
      finalState = state;
      close();
    }
  };

  stop.addEventListener("click", () => {
    if (stopping) return;
    if (ended) {
      notice = ALREADY_ENDED_STATES.has(finalState) ? ALREADY_ENDED : "";
      showAlert();
      return;
    }
    stopping = true;
    stop.disabled = true;
    notice = "";
    showAlert();
    deps.client
      .stop(runId)
      .then(
        (result) => {
          if (disposed) return;
          if (isProblem(result)) {
            notice = result.detail ?? result.title;
          } else if (result.state === RunState.Completed || result.state === RunState.Failed) {
            notice = ALREADY_ENDED;
          }
          if (!isProblem(result) && streamLost && !ended) {
            showState(result.state, result.failureReason);
          }
          showAlert();
        },
        () => {
          if (disposed) return;
          notice = "Cannot reach the server. Try again.";
          showAlert();
        },
      )
      .finally(() => {
        stopping = false;
        if (!disposed) stop.disabled = false;
      });
  });

  const follow = (): void => {
    const es = deps.openEvents(`${deps.baseUrl}/v1/runs/${encodeURIComponent(runId)}/events`);
    source = es;
    es.addEventListener("chunk", (event) => {
      const data = parse(event);
      if (data === undefined) return;
      const seq = Number(data.get("seq"));
      const text = data.get("text");
      if (ended || !Number.isFinite(seq) || typeof text !== "string" || seq <= lastSeq) return;
      lastSeq = seq;
      log.append(document.createTextNode(text));
    });
    es.addEventListener("state", (event) => {
      const data = parse(event);
      const state = data?.get("state");
      if (typeof state !== "string" || ended) return;
      showState(state, data?.get("failureReason"));
    });
    // The browser reconnects by itself while readyState is CONNECTING. CLOSED means it gave up
    // (e.g. 404): tell the user, unless the run already ended.
    es.addEventListener("error", () => {
      if (ended || disposed || es.readyState !== EVENT_SOURCE_CLOSED) return;
      streamLost = true;
      notice = "The live output stopped before the run ended. Reload to try again.";
      showAlert();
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
      stop.disabled = false;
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
