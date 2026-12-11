// Public API v1 of control-api. Source of truth for the UI and CLI clients.
// Published path after implementation: services/control-api/api/v1/main.tsp
import "@typespec/http";

using Http;

@service(#{ title: "Control API" })
@route("/v1")
namespace ControlApi.V1;

enum RunState {
  running,
  completed,
  stopped,
  failed,
}

model Run {
  @visibility(Lifecycle.Read) id: string;
  prompt: string;
  @visibility(Lifecycle.Read) state: RunState;
  @visibility(Lifecycle.Read) failureReason?: string;
  @visibility(Lifecycle.Read) createdAt: utcDateTime;
  @visibility(Lifecycle.Read) endedAt?: utcDateTime;
}

model RunSummary {
  id: string;
  state: RunState;
  createdAt: utcDateTime;
}

model OutputChunk {
  seq: int64;
  text: string;
}

model RunPage {
  items: RunSummary[];
  nextCursor?: string;
}

model OutputPage {
  items: OutputChunk[];
}

@error
model Problem {
  // RFC 9457 problem details
  type: string;
  title: string;
  status: int32;
  detail?: string;
}

model StartRun {
  // Not empty. A prompt of only whitespace also gives 400. The maximum length is configured
  // (CONTROL_API_MAX_PROMPT_CHARS), so the contract states no maxLength; a longer prompt gives 400.
  @minLength(1) prompt: string;
}

@route("/runs")
interface Runs {
  // FR-001, FR-002, FR-007b
  @summary("Start a run")
  @post start(@body body: StartRun): {
    @statusCode _: 201;
    @body run: Run;
  } | {
    @statusCode _: 400; // empty or too long prompt
    @body problem: Problem;
  } | {
    @statusCode _: 429; // configured maximum of running runs reached
    @body problem: Problem;
  } | {
    @statusCode _: 500; // the run could not be stored; no run started; try again
    @body problem: Problem;
  };

  // FR-007a: newest first
  @summary("List runs, newest first")
  @get list(@query cursor?: string, @query @minValue(1) limit?: int32): RunPage | {
    @statusCode _: 400; // limit below 1, above int32, or not a whole number, or cursor not a run id
    @body problem: Problem;
  } | {
    @statusCode _: 500; // the runs could not be read; try again
    @body problem: Problem;
  };

  // FR-007
  @summary("Get a run")
  @get @route("/{id}") get(@path id: string): Run | {
    @statusCode _: 404;
    @body problem: Problem;
  } | {
    @statusCode _: 500; // the run could not be read; try again
    @body problem: Problem;
  };

  // FR-007: output so far, from a sequence number
  @summary("Get run output from a sequence number")
  @get @route("/{id}/output") output(@path id: string, @query afterSeq?: int64): OutputPage | {
    @statusCode _: 400; // afterSeq not a whole number
    @body problem: Problem;
  } | {
    @statusCode _: 500; // the output could not be read; try again
    @body problem: Problem;
  };

  // FR-003, FR-007, US4-2: live stream. Resume rules: T078, tests/contract/events_reconnect.rs.
  /**
   * Live stream of run events, as Server-Sent Events (`text/event-stream`).
   *
   * Events:
   * - `chunk`: data `{seq, text}` and field `id: <seq>`. Chunks come in seq order.
   * - `state`: data `{state, failureReason?}` and no `id` field. It comes once, when the run is final. Then the stream ends.
   *
   * Resume with `Last-Event-ID`:
   * - The stream can end without a `state` event, e.g. a store error. Reconnect with `Last-Event-ID` set to the last chunk seq.
   * - A whole number `n`: the stream starts with seq `n + 1`, with no duplicate and no gap.
   * - An id at or above the last seq gives only later events.
   * - An id that is not a whole number, or 0, replays from seq 1. Without the header, the stream also starts with seq 1.
   * - Whitespace around the id is ignored.
   * - The `state` event has no `id`, so the last chunk seq stays the resume point.
   *
   * 404 for an unknown run, so `EventSource` stops instead of reconnecting.
   */
  @summary("Stream run events (Server-Sent Events)")
  @get @route("/{id}/events") events(
    @path id: string,
    @header("Last-Event-ID") lastEventId?: string,
  ): {
    @header contentType: "text/event-stream";
    @body stream: string;
  } | {
    @statusCode _: 404;
    @body problem: Problem;
  } | {
    @statusCode _: 500; // the run could not be read before the stream starts; try again
    @body problem: Problem;
  };

  /**
   * Stop a running run. A final run does not change: the answer is the run as it is (idempotent).
   *
   * Two `500` cases:
   * - The stop did not reach the run's workflow. The run stays running. Try again.
   * - The stop was sent, but the new state was not stored. The run ends `stopped`; the state may not show yet. Read the run again later.
   */
  // FR-004, FR-005: idempotent
  @summary("Stop a run")
  @post @route("/{id}/stop") stop(@path id: string): Run | {
    @statusCode _: 404;
    @body problem: Problem;
  } | {
    @statusCode _: 500; // the stop did not reach the workflow (try again), or the stop was sent and the state is not stored yet
    @body problem: Problem;
  };
}
