import { parse } from "uri-template";
import { RunsClientContext } from "./runsClientContext.js";
import { createRestError } from "../../helpers/error.js";
import type { OperationOptions } from "../../helpers/interfaces.js";
import {
  jsonOutputPageToApplicationTransform,
  jsonProblemToApplicationTransform,
  jsonRunPageToApplicationTransform,
  jsonRunToApplicationTransform,
  jsonStartRunToTransportTransform,
} from "../../models/internal/serializers.js";
import type { OutputPage, Problem, Run, RunPage, StartRun } from "../../models/models.js";

export interface StartOptions extends OperationOptions {}
export async function start(
  client: RunsClientContext,
  body: StartRun,
  options?: StartOptions,
): Promise<Run | Problem> {
  const path = parse("/v1/runs").expand({});
  const httpRequestOptions = {
    headers: {},
    body: jsonStartRunToTransportTransform(body),
  };
  const response = await client.pathUnchecked(path).post(httpRequestOptions);

  if (typeof options?.operationOptions?.onResponse === "function") {
    options?.operationOptions?.onResponse(response);
  }
  if (+response.status === 201 && response.headers["content-type"]?.includes("application/json")) {
    return jsonRunToApplicationTransform(response.body)!;
  }
  if (+response.status === 400 && response.headers["content-type"]?.includes("application/json")) {
    return jsonProblemToApplicationTransform(response.body)!;
  }
  if (+response.status === 429 && response.headers["content-type"]?.includes("application/json")) {
    return jsonProblemToApplicationTransform(response.body)!;
  }
  if (+response.status === 500 && response.headers["content-type"]?.includes("application/json")) {
    return jsonProblemToApplicationTransform(response.body)!;
  }
  throw createRestError(response);
}
export interface ListOptions extends OperationOptions {
  cursor?: string;
  limit?: number;
}
export async function list(
  client: RunsClientContext,
  options?: ListOptions,
): Promise<RunPage | Problem> {
  const path = parse("/v1/runs{?cursor,limit}").expand({
    ...(options?.cursor && { cursor: options.cursor }),
    ...(options?.limit && { limit: options.limit }),
  });
  const httpRequestOptions = {
    headers: {},
  };
  const response = await client.pathUnchecked(path).get(httpRequestOptions);

  if (typeof options?.operationOptions?.onResponse === "function") {
    options?.operationOptions?.onResponse(response);
  }
  if (+response.status === 200 && response.headers["content-type"]?.includes("application/json")) {
    return jsonRunPageToApplicationTransform(response.body)!;
  }
  if (+response.status === 400 && response.headers["content-type"]?.includes("application/json")) {
    return jsonProblemToApplicationTransform(response.body)!;
  }
  if (+response.status === 500 && response.headers["content-type"]?.includes("application/json")) {
    return jsonProblemToApplicationTransform(response.body)!;
  }
  throw createRestError(response);
}
export interface GetOptions extends OperationOptions {}
export async function get(
  client: RunsClientContext,
  id: string,
  options?: GetOptions,
): Promise<Run | Problem> {
  const path = parse("/v1/runs/{id}").expand({
    id: id,
  });
  const httpRequestOptions = {
    headers: {},
  };
  const response = await client.pathUnchecked(path).get(httpRequestOptions);

  if (typeof options?.operationOptions?.onResponse === "function") {
    options?.operationOptions?.onResponse(response);
  }
  if (+response.status === 200 && response.headers["content-type"]?.includes("application/json")) {
    return jsonRunToApplicationTransform(response.body)!;
  }
  if (+response.status === 404 && response.headers["content-type"]?.includes("application/json")) {
    return jsonProblemToApplicationTransform(response.body)!;
  }
  if (+response.status === 500 && response.headers["content-type"]?.includes("application/json")) {
    return jsonProblemToApplicationTransform(response.body)!;
  }
  throw createRestError(response);
}
export interface OutputOptions extends OperationOptions {
  afterSeq?: bigint;
}
export async function output(
  client: RunsClientContext,
  id: string,
  options?: OutputOptions,
): Promise<OutputPage | Problem> {
  const path = parse("/v1/runs/{id}/output{?afterSeq}").expand({
    id: id,
    ...(options?.afterSeq && { afterSeq: options.afterSeq }),
  });
  const httpRequestOptions = {
    headers: {},
  };
  const response = await client.pathUnchecked(path).get(httpRequestOptions);

  if (typeof options?.operationOptions?.onResponse === "function") {
    options?.operationOptions?.onResponse(response);
  }
  if (+response.status === 200 && response.headers["content-type"]?.includes("application/json")) {
    return jsonOutputPageToApplicationTransform(response.body)!;
  }
  if (+response.status === 400 && response.headers["content-type"]?.includes("application/json")) {
    return jsonProblemToApplicationTransform(response.body)!;
  }
  if (+response.status === 500 && response.headers["content-type"]?.includes("application/json")) {
    return jsonProblemToApplicationTransform(response.body)!;
  }
  throw createRestError(response);
}
export interface EventsOptions extends OperationOptions {
  lastEventId?: string;
}
/**
 * Live stream of run events, as Server-Sent Events (`text/event-stream`).
 * Events: - `chunk`: data `{seq, text}` and field `id: <seq>`. Chunks come in
 * seq order. - `state`: data `{state, failureReason?}` and no `id` field. It
 * comes once, when the run is final. Then the stream ends. Resume with
 * `Last-Event-ID`: - The stream can end without a `state` event, e.g. a store
 * error. Reconnect with `Last-Event-ID` set to the last chunk seq. - A whole
 * number `n`: the stream starts with seq `n + 1`, with no duplicate and no gap.
 * - An id at or above the last seq gives only later events. - An id that is not
 * a whole number, or 0, replays from seq 1. Without the header, the stream also
 * starts with seq 1. - Whitespace around the id is ignored. - The `state` event
 * has no `id`, so the last chunk seq stays the resume point. 404 for an unknown
 * run, so `EventSource` stops instead of reconnecting.
 *
 * @param {RunsClientContext} client
 * @param {string} id
 * @param {EventsOptions} [options]
 */
export async function events(
  client: RunsClientContext,
  id: string,
  options?: EventsOptions,
): Promise<string | Problem> {
  const path = parse("/v1/runs/{id}/events").expand({
    id: id,
  });
  const httpRequestOptions = {
    headers: {
      ...(options?.lastEventId && { "last-event-id": options.lastEventId }),
    },
  };
  const response = await client.pathUnchecked(path).get(httpRequestOptions);

  if (typeof options?.operationOptions?.onResponse === "function") {
    options?.operationOptions?.onResponse(response);
  }
  if (+response.status === 200 && response.headers["content-type"]?.includes("text/event-stream")) {
    return response.body!;
  }
  if (+response.status === 404 && response.headers["content-type"]?.includes("application/json")) {
    return jsonProblemToApplicationTransform(response.body)!;
  }
  if (+response.status === 500 && response.headers["content-type"]?.includes("application/json")) {
    return jsonProblemToApplicationTransform(response.body)!;
  }
  throw createRestError(response);
}
export interface StopOptions extends OperationOptions {}
/**
 * Stop a running run. A final run does not change: the answer is the run as it
 * is (idempotent). Two `500` cases: - The stop did not reach the run's
 * workflow. The run stays running. Try again. - The stop was sent, but the new
 * state was not stored. The run ends `stopped`; the state may not show yet.
 * Read the run again later.
 *
 * @param {RunsClientContext} client
 * @param {string} id
 * @param {StopOptions} [options]
 */
export async function stop(
  client: RunsClientContext,
  id: string,
  options?: StopOptions,
): Promise<Run | Problem> {
  const path = parse("/v1/runs/{id}/stop").expand({
    id: id,
  });
  const httpRequestOptions = {
    headers: {},
  };
  const response = await client.pathUnchecked(path).post(httpRequestOptions);

  if (typeof options?.operationOptions?.onResponse === "function") {
    options?.operationOptions?.onResponse(response);
  }
  if (+response.status === 200 && response.headers["content-type"]?.includes("application/json")) {
    return jsonRunToApplicationTransform(response.body)!;
  }
  if (+response.status === 404 && response.headers["content-type"]?.includes("application/json")) {
    return jsonProblemToApplicationTransform(response.body)!;
  }
  if (+response.status === 500 && response.headers["content-type"]?.includes("application/json")) {
    return jsonProblemToApplicationTransform(response.body)!;
  }
  throw createRestError(response);
}
