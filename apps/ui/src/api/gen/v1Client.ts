import {
  createRunsClientContext,
  type RunsClientContext,
  type RunsClientOptions,
} from "./api/runsClient/runsClientContext.js";
import {
  events,
  type EventsOptions,
  get,
  type GetOptions,
  list,
  type ListOptions,
  output,
  type OutputOptions,
  start,
  type StartOptions,
  stop,
  type StopOptions,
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
  async events(id: string, options?: EventsOptions) {
    return events(this.#context, id, options);
  }
  async stop(id: string, options?: StopOptions) {
    return stop(this.#context, id, options);
  }
}
