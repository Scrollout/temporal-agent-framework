import {
  createRunsClientContext,
  type RunsClientContext,
  type RunsClientOptions,
} from "./api/runsClient/runsClientContext.js";
import {
  events,
  EventsOptions,
  get,
  type GetOptions,
  list,
  type ListOptions,
  output,
  type OutputOptions,
  start,
  type StartOptions,
  stop,
  StopOptions,
} from "./api/runsClient/runsClientOperations.js";
import type { V1ClientOptions } from "./api/v1ClientContext.js";
import type { StartRun } from "./models/models.js";

export class V1Client {
  runsClient: RunsClient;
  constructor(endpoint: string, options?: V1ClientOptions) {
    this.runsClient = new RunsClient(endpoint, options);
  }
}
export class RunsClient {
  #context: RunsClientContext;
  constructor(endpoint: string, options?: RunsClientOptions) {
    this.#context = createRunsClientContext(endpoint, options);
  }
  async start(body: StartRun, options?: StartOptions) {
    return start(this.#context, body, options);
  }
  async list(options?: ListOptions) {
    return list(this.#context, options);
  }
  async get(id: string, options?: GetOptions) {
    return get(this.#context, id, options);
  }
  async output(id: string, options?: OutputOptions) {
    return output(this.#context, id, options);
  }
  /**
   * Live stream of run events, as Server-Sent Events (`text/event-stream`).
   * Events: - `chunk`: data `{seq, text}` and field `id: <seq>`. Chunks come in
   * seq order. - `state`: data `{state, failureReason?}` and no `id` field. It
   * comes once, when the run is final. Then the stream ends. Resume with
   * `Last-Event-ID`: - The stream can end without a `state` event, e.g. a store
   * error. Reconnect with `Last-Event-ID` set to the last chunk seq. - A whole
   * number `n`: the stream starts with seq `n + 1`, with no duplicate and no
   * gap. - An id at or above the last seq gives only later events. - An id that
   * is not a whole number, or 0, replays from seq 1. Without the header, the
   * stream also starts with seq 1. - Whitespace around the id is ignored. - The
   * `state` event has no `id`, so the last chunk seq stays the resume point.
   * 404 for an unknown run, so `EventSource` stops instead of reconnecting.
   *
   * @param {string} id
   * @param {EventsOptions} [options]
   */
  async events(id: string, options?: EventsOptions) {
    return events(this.#context, id, options);
  }
  /**
   * Stop a running run. A final run does not change: the answer is the run as
   * it is (idempotent). Two `500` cases: - The stop did not reach the run's
   * workflow. The run stays running. Try again. - The stop was sent, but the
   * new state was not stored. The run ends `stopped`; the state may not show
   * yet. Read the run again later.
   *
   * @param {string} id
   * @param {StopOptions} [options]
   */
  async stop(id: string, options?: StopOptions) {
    return stop(this.#context, id, options);
  }
}
