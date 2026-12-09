// Run view (US1, US2, US4, FR-003, FR-004, FR-005, FR-006, FR-007).
// DOM contract (tests/run.test.ts, tests/e2e/): the prompt, the state in role="status", the
// streamed text in role="log", the failure reason and messages in role="alert", a button "Stop",
// and a link "Start a new run" to "#/" (the start form; messages tell the user to start a new
// run, T122). While the view reconnects, it shows no message.
// Live output comes from GET {baseUrl}/v1/runs/{id}/events (SSE, research R5, R7a).
// Reconnect (US4, T079): the browser reconnects by itself with Last-Event-ID while readyState is
// CONNECTING. If the stream closes before a final state (e.g. a 5xx on a reconnect): the view
// waits, checks the run with `client.get`, and opens a new stream. A new EventSource cannot send
// Last-Event-ID, so the server replays from the start; the view skips each chunk with
// seq <= the last seq it showed, so no text repeats and none is lost. The waits come from
// `reconnectDelaysMs`; a stream that opens again restores them. If the waits are used up: the
// message says to reload. If the run is not found: the server reason shows. Dispose stops a retry.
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
  // Waits in ms before each reopen of a closed stream. Default: DEFAULT_RECONNECT_DELAYS_MS.
  reconnectDelaysMs?: readonly number[];
}

// Bounded backoff: about 30 s in total, then the view asks the user to reload.
export const DEFAULT_RECONNECT_DELAYS_MS: readonly number[] = [
  500, 1_000, 2_000, 4_000, 8_000, 15_000,
];

export interface RunViewHandle {
  dispose(): void;
}

const EVENT_SOURCE_CLOSED = 2;
const FINAL_STATES = new Set(["completed", "stopped", "failed"]);
const ALREADY_ENDED = "The run already ended. Its state does not change.";
const STREAM_LOST = "The live output stopped before the run ended. Reload to try again.";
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
  const reconnectDelays = deps.reconnectDelaysMs ?? DEFAULT_RECONNECT_DELAYS_MS;
  // Reopens since the last stream that opened; indexes reconnectDelays.
  let reconnects = 0;
  let retryTimer: ReturnType<typeof setTimeout> | undefined;

  const close = (): void => {
    source?.close();
    if (retryTimer !== undefined) clearTimeout(retryTimer);
    retryTimer = undefined;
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
    streamLost = false;
    // Events from a stream the view replaced do not count.
    const current = (): boolean => source === es && !disposed;
    es.addEventListener("open", () => {
      if (current()) reconnects = 0;
    });
    es.addEventListener("chunk", (event) => {
      if (!current()) return;
      reconnects = 0;
      const data = parse(event);
      if (data === undefined) return;
      const seq = Number(data.get("seq"));
      const text = data.get("text");
      if (ended || !Number.isFinite(seq) || typeof text !== "string" || seq <= lastSeq) return;
      lastSeq = seq;
      log.append(document.createTextNode(text));
    });
    es.addEventListener("state", (event) => {
      if (!current()) return;
      const data = parse(event);
      const state = data?.get("state");
      if (typeof state !== "string" || ended) return;
      showState(state, data?.get("failureReason"));
    });
    // The browser reconnects by itself while readyState is CONNECTING. CLOSED means it gave up
    // (e.g. a 5xx): reopen, unless the run already ended.
    es.addEventListener("error", () => {
      if (!current() || ended || es.readyState !== EVENT_SOURCE_CLOSED) return;
      es.close();
      streamLost = true;
      reconnect();
    });
  };

  // Wait, check that the run still exists, then open a new stream. A failed check uses one wait.
  const reconnect = (): void => {
    const delay = reconnectDelays[reconnects];
    if (delay === undefined) {
      notice = STREAM_LOST;
      showAlert();
      return;
    }
    reconnects += 1;
    retryTimer = setTimeout(() => {
      retryTimer = undefined;
      if (disposed || ended) return;
      deps.client.get(runId).then(
        (result) => {
          if (disposed || ended) return;
          if (isProblem(result)) {
            if (result.status === 404) {
              notice = result.detail ?? result.title;
              showAlert();
              return;
            }
            reconnect();
            return;
          }
          follow();
        },
        () => {
          if (!disposed && !ended) reconnect();
        },
      );
    }, delay);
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
