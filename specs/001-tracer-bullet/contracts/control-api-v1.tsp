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
  prompt: string;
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
  @get list(@query cursor?: string, @query limit?: int32): RunPage | {
    @statusCode _: 400; // limit below 1 or not a whole number, or cursor not a run id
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

  // FR-003: live stream, Server-Sent Events (text/event-stream).
  // Events: "chunk" {seq, text}; "state" {state, failureReason?}.
  // The stream starts after Last-Event-ID (= seq) if the client sends it, and ends after a
  // final "state" event. 404 for an unknown run, so EventSource stops instead of reconnecting.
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

  // FR-004, FR-005: idempotent
  @summary("Stop a run")
  @post @route("/{id}/stop") stop(@path id: string): Run | {
    @statusCode _: 404;
    @body problem: Problem;
  } | {
    @statusCode _: 500; // the run could not be stopped; it stays running; try again
    @body problem: Problem;
  };
}
