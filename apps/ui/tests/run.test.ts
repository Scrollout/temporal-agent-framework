// @vitest-environment jsdom
//
// UI tests for US1 (T047): the start form and the run view.
// Source: spec.md US1, FR-001, FR-002 (empty prompt rejected), FR-003 (streamed answer), FR-006
// (states), data-model.md Run.prompt, Run.state, Run.failure_reason; api/v1/main.tsp (Run,
// Problem, events: `chunk` with id <seq> and data {seq, text}, `state` with data
// {state, failureReason?}); research.md R5 (SSE), R7a (EventSource, injected client), R9.
//
// Test-first: src/views/start.ts and src/views/run.ts are stubs until T056.
//
// DOM contract the views must meet (Playwright tests in tests/e2e/ use it too):
// - start form: <form>, <textarea name="prompt">, a submit <button>, messages in role="alert";
// - run view: the prompt text, the state in role="status", the answer in role="log" (plain text,
//   never HTML), the failure reason in role="alert", a link "Start a new run" to "#/".
// Assumptions (not fixed elsewhere):
// - the start form sends the prompt as typed; it checks only "not empty after trimming"
//   (the server checks the maximum length, FR-007b and Run.prompt);
// - the start form sends one request at a time; a second submit while one is pending is ignored;
// - the run view closes its EventSource after the final `state` event, so the browser does not
//   reconnect to a finished stream.
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import { RunState, type Problem, type Run } from "../src/api/client.js";
import { mountStartView } from "../src/views/start.js";
import { mountRunView, type EventSourceLike } from "../src/views/run.js";

const BASE_URL = "http://api.test";
const RUN_ID = "0193a5b2-7c00-7000-8000-000000000001";

function run(overrides: Partial<Run> = {}): Run {
  return {
    id: RUN_ID,
    prompt: "say hello",
    state: RunState.Running,
    createdAt: new Date("2026-12-09T10:00:00Z"),
    ...overrides,
  };
}

function problem(status: number, detail: string): Problem {
  return { type: "about:blank", title: "Rejected", status, detail };
}

let root: HTMLElement;

beforeEach(() => {
  root = document.createElement("div");
  document.body.append(root);
});

afterEach(() => {
  root.remove();
});

function find(selector: string): Element {
  const el = root.querySelector(selector);
  if (el === null) throw new Error(`no element matches ${selector}`);
  return el;
}

function textOf(selector: string): string {
  return root.querySelector(selector)?.textContent?.trim() ?? "";
}

const alertText = () => textOf('[role="alert"]');
const output = () => textOf('[role="log"]');
const state = () => textOf('[role="status"]');

// ---------- start form ----------

function setupStart(start: (body: { prompt: string }) => Promise<Run | Problem>) {
  const client = { start: vi.fn(start) };
  const onStarted = vi.fn<(run: Run) => void>();
  mountStartView(root, { client, onStarted });
  return { client, onStarted };
}

function submit(prompt: string): void {
  const field = root.querySelector<HTMLTextAreaElement>('textarea[name="prompt"]');
  const form = root.querySelector<HTMLFormElement>("form");
  if (field === null || form === null) throw new Error("no start form");
  field.value = prompt;
  form.requestSubmit();
}

describe("start form", () => {
  it("shows a prompt field and a submit button", () => {
    setupStart(() => Promise.resolve(run()));
    expect(find('textarea[name="prompt"]')).toBeTruthy();
    expect(find('form button[type="submit"], form button:not([type])')).toBeTruthy();
  });

  it.each(["", "   ", " \n\t "])("rejects the empty prompt %j without a request", (prompt) => {
    const { client, onStarted } = setupStart(() => Promise.resolve(run()));
    submit(prompt);
    expect(alertText()).not.toBe("");
    expect(client.start).not.toHaveBeenCalled();
    expect(onStarted).not.toHaveBeenCalled();
  });

  it("starts a run with the prompt and hands the run on", async () => {
    const started = run({ prompt: "hello" });
    const { client, onStarted } = setupStart(() => Promise.resolve(started));
    submit("hello");
    await vi.waitFor(() => expect(onStarted).toHaveBeenCalledWith(started));
    expect(client.start).toHaveBeenCalledTimes(1);
    expect(client.start).toHaveBeenCalledWith({ prompt: "hello" });
    expect(alertText()).toBe("");
  });

  it("clears an earlier validation message after a valid start", async () => {
    const { onStarted } = setupStart(() => Promise.resolve(run()));
    submit("");
    expect(alertText()).not.toBe("");
    submit("hello");
    await vi.waitFor(() => expect(onStarted).toHaveBeenCalled());
    expect(alertText()).toBe("");
  });

  it.each([
    [400, "The prompt is longer than 10000 characters."],
    [429, "Too many running runs. Wait for one to end."],
  ])("shows the server reason for %i", async (status, detail) => {
    const { onStarted } = setupStart(() => Promise.resolve(problem(status, detail)));
    submit("hello");
    await vi.waitFor(() => expect(alertText()).toContain(detail));
    expect(onStarted).not.toHaveBeenCalled();
  });

  it("shows a readable message when the API cannot be reached, and can try again", async () => {
    let calls = 0;
    const { onStarted } = setupStart(() => {
      calls += 1;
      return calls === 1 ? Promise.reject(new TypeError("fetch failed")) : Promise.resolve(run());
    });
    submit("hello");
    await vi.waitFor(() => expect(alertText()).not.toBe(""));
    expect(onStarted).not.toHaveBeenCalled();

    submit("hello");
    await vi.waitFor(() => expect(onStarted).toHaveBeenCalledTimes(1));
  });

  it("sends one request when submitted twice quickly", async () => {
    let resolveStart: ((value: Run) => void) | undefined;
    const pending = new Promise<Run>((r) => {
      resolveStart = r;
    });
    const { client, onStarted } = setupStart(() => pending);
    submit("hello");
    submit("hello");
    resolveStart?.(run());
    await vi.waitFor(() => expect(onStarted).toHaveBeenCalledTimes(1));
    expect(client.start).toHaveBeenCalledTimes(1);
  });
});

// ---------- run view ----------

class FakeEventSource implements EventSourceLike {
  readonly listeners = new Map<string, ((event: MessageEvent<string>) => void)[]>();
  closed = false;
  readyState = 1;

  constructor(readonly url: string) {}

  addEventListener(type: string, listener: (event: MessageEvent<string>) => void): void {
    this.listeners.set(type, [...(this.listeners.get(type) ?? []), listener]);
  }

  close(): void {
    this.closed = true;
  }

  emit(type: string, data: unknown, lastEventId = ""): void {
    const event = new MessageEvent<string>(type, { data: JSON.stringify(data), lastEventId });
    for (const listener of this.listeners.get(type) ?? []) listener(event);
  }

  fail(readyState: number): void {
    this.readyState = readyState;
    for (const listener of this.listeners.get("error") ?? []) listener(new MessageEvent("error"));
  }

  chunk(seq: number, chunkText: string): void {
    this.emit("chunk", { seq, text: chunkText }, String(seq));
  }
}

function setupRun(
  current: Run | Problem = run(),
  stopResult: () => Promise<Run | Problem> = () => Promise.resolve(run()),
) {
  const sources: FakeEventSource[] = [];
  const client = {
    get: vi.fn((_id: string) => Promise.resolve(current)),
    stop: vi.fn((_id: string) => stopResult()),
  };
  const handle = mountRunView(root, RUN_ID, {
    client,
    baseUrl: BASE_URL,
    openEvents: (url) => {
      const source = new FakeEventSource(url);
      sources.push(source);
      return source;
    },
  });
  const events = async (): Promise<FakeEventSource> => {
    await vi.waitFor(() => expect(sources).toHaveLength(1));
    const [source] = sources;
    if (source === undefined) throw new Error("no event stream");
    return source;
  };
  return { client, handle, events };
}

describe("run view", () => {
  it("loads the run and follows its event stream", async () => {
    const { client, events } = setupRun();
    const source = await events();
    expect(source.url).toBe(`${BASE_URL}/v1/runs/${RUN_ID}/events`);
    expect(client.get).toHaveBeenCalledWith(RUN_ID);
    await vi.waitFor(() => expect(root.textContent).toContain("say hello"));
    expect(state()).toContain("running");
  });

  it("appends streamed chunks in order as they arrive", async () => {
    const { events } = setupRun();
    const source = await events();
    source.chunk(1, "Hel");
    expect(output()).toBe("Hel");
    source.chunk(2, "lo, ");
    source.chunk(3, "world");
    expect(output()).toBe("Hello, world");
    expect(state()).toContain("running");
  });

  it("does not append a chunk twice", async () => {
    const { events } = setupRun();
    const source = await events();
    source.chunk(1, "one ");
    source.chunk(2, "two");
    source.chunk(2, "two");
    source.chunk(1, "one ");
    expect(output()).toBe("one two");
  });

  it("shows chunk text as text, never as HTML", async () => {
    const { events } = setupRun();
    const source = await events();
    source.chunk(1, '<img src="x" onerror="alert(1)"><b>bold</b>');
    expect(output()).toBe('<img src="x" onerror="alert(1)"><b>bold</b>');
    expect(root.querySelector('[role="log"] img, [role="log"] b')).toBeNull();
  });

  it.each([RunState.Completed, RunState.Stopped])(
    "shows the final state %s, keeps the text, and closes the stream",
    async (final) => {
      const { events } = setupRun();
      const source = await events();
      source.chunk(1, "done text");
      source.emit("state", { state: final });
      expect(state()).toContain(final);
      expect(output()).toBe("done text");
      expect(alertText()).toBe("");
      expect(source.closed).toBe(true);
    },
  );

  it("shows the failure reason of a failed run", async () => {
    const { events } = setupRun();
    const source = await events();
    source.chunk(1, "partial");
    source.emit("state", {
      state: RunState.Failed,
      failureReason: "The credential is not valid. Renew it.",
    });
    expect(state()).toContain("failed");
    expect(alertText()).toContain("The credential is not valid. Renew it.");
    expect(output()).toBe("partial");
    expect(source.closed).toBe(true);
  });

  it("shows a run that already ended from its stored output and state", async () => {
    const ended = run({
      state: RunState.Failed,
      failureReason: "Provider error.",
      endedAt: new Date("2026-12-09T10:01:00Z"),
    });
    const { events } = setupRun(ended);
    const source = await events();
    // The server replays the stored chunks, then the state (contract: events).
    source.chunk(1, "stored");
    source.emit("state", { state: RunState.Failed, failureReason: "Provider error." });
    expect(output()).toBe("stored");
    expect(state()).toContain("failed");
    expect(alertText()).toContain("Provider error.");
  });

  it("shows a readable message for an unknown run", async () => {
    setupRun(problem(404, "Run not found."));
    await vi.waitFor(() => expect(alertText()).toContain("Run not found."));
  });

  it("shows a readable message when the stream closes without a final state", async () => {
    const { events } = setupRun();
    const source = await events();
    source.chunk(1, "partial");
    source.fail(2);
    expect(alertText()).not.toBe("");
    expect(output()).toBe("partial");
  });

  it("shows no message while the browser is reconnecting", async () => {
    const { events } = setupRun();
    const source = await events();
    source.fail(0);
    expect(alertText()).toBe("");
  });

  it("keeps the failure reason when the stream closes after the final state", async () => {
    const { events } = setupRun();
    const source = await events();
    source.emit("state", { state: RunState.Failed, failureReason: "Provider error." });
    source.fail(2);
    expect(alertText()).toContain("Provider error.");
  });

  // T122: messages tell the user to start a new run; the view offers the way back to the form.
  it("links back to the start form", async () => {
    const { events } = setupRun();
    await events();
    const link = root.querySelector<HTMLAnchorElement>('a[href="#/"]');
    expect(link?.textContent).toBe("Start a new run");
  });

  it("links back to the start form when the run cannot be loaded", async () => {
    setupRun(problem(404, "Run not found."));
    await vi.waitFor(() => expect(alertText()).toContain("Run not found."));
    expect(root.querySelector('a[href="#/"]')).not.toBeNull();
  });

  it("closes the stream when the view is disposed", async () => {
    const { handle, events } = setupRun();
    const source = await events();
    handle.dispose();
    expect(source.closed).toBe(true);
  });
});

// ---------- Stop button (US2, T065) ----------
// Source: spec.md US2 (acceptance 1 and 2), FR-004, FR-005, edge case "stop twice";
// contracts/control-api-v1.tsp (`stop`: idempotent, returns the current Run, or 404 Problem).
// Assumptions (not fixed elsewhere):
// - the button is a <button> named "Stop"; it is disabled until the run is loaded;
// - the view keeps following the stream after a stop and shows the final state from the stream,
//   so text stored before the stop is not lost; the stop response only drives messages;
// - if the stop response says `completed` or `failed`, or the view already showed `completed` or
//   `failed`: the state stays and a message in role="alert" says that the run already ended;
// - if the view already showed `stopped` (e.g. a second Stop): the state stays and no message
//   appears; like `cli stop`, which prints only `stopped` (edge case "stop twice", FR-008, T140);
// - after the view showed a final state, Stop sends no request: a final state does not change,
//   so the view answers from the state it shows.

function stopButton(): HTMLButtonElement {
  const button = [...root.querySelectorAll("button")].find((b) => b.textContent === "Stop");
  if (button === undefined) throw new Error("no Stop button");
  return button;
}

describe("Stop button", () => {
  it("is disabled until the run is loaded", async () => {
    const { events } = setupRun();
    expect(stopButton().disabled).toBe(true);
    await events();
    expect(stopButton().disabled).toBe(false);
  });

  it("stops the run, keeps the text, and shows stopped", async () => {
    const { client, events } = setupRun(run(), () =>
      Promise.resolve(run({ state: RunState.Running })),
    );
    const source = await events();
    source.chunk(1, "partial ");
    stopButton().click();
    expect(client.stop).toHaveBeenCalledTimes(1);
    expect(client.stop).toHaveBeenCalledWith(RUN_ID);
    await vi.waitFor(() => expect(stopButton().disabled).toBe(false));
    source.emit("state", { state: RunState.Stopped });
    expect(state()).toContain("stopped");
    expect(output()).toBe("partial");
    expect(alertText()).toBe("");
  });

  it("accepts no text after the stream says stopped", async () => {
    const { events } = setupRun(run(), () => Promise.resolve(run({ state: RunState.Running })));
    const source = await events();
    source.chunk(1, "before ");
    stopButton().click();
    source.emit("state", { state: RunState.Stopped });
    source.chunk(2, "after");
    expect(output()).toBe("before");
    expect(state()).toContain("stopped");
    expect(source.closed).toBe(true);
  });

  it("sends one request when pressed twice quickly", async () => {
    let resolveStop: ((value: Run) => void) | undefined;
    const pending = new Promise<Run>((r) => {
      resolveStop = r;
    });
    const { client, events } = setupRun(run(), () => pending);
    await events();
    stopButton().click();
    stopButton().click();
    expect(client.stop).toHaveBeenCalledTimes(1);
    resolveStop?.(run({ state: RunState.Stopped }));
    await vi.waitFor(() => expect(stopButton().disabled).toBe(false));
    expect(client.stop).toHaveBeenCalledTimes(1);
  });

  it.each([RunState.Completed, RunState.Failed])(
    "keeps the state %s and says the run already ended",
    async (final) => {
      const { events } = setupRun(run(), () => Promise.resolve(run({ state: final })));
      const source = await events();
      source.chunk(1, "text");
      stopButton().click();
      await vi.waitFor(() => expect(alertText()).toMatch(/already ended/i));
      // The stream still delivers the rest and the final state; the message stays.
      source.chunk(2, " end");
      source.emit("state", { state: final, failureReason: "Provider error." });
      expect(state()).toContain(final);
      expect(output()).toBe("text end");
      expect(alertText()).toMatch(/already ended/i);
    },
  );

  it.each([RunState.Completed, RunState.Failed])(
    "says the run already ended when the view already shows %s, without a request",
    async (final) => {
      const { client, events } = setupRun(run(), () => Promise.resolve(run({ state: final })));
      const source = await events();
      source.chunk(1, "all text");
      source.emit("state", { state: final, failureReason: "Provider error." });
      stopButton().click();
      await vi.waitFor(() => expect(alertText()).toMatch(/already ended/i));
      expect(state()).toContain(final);
      expect(output()).toBe("all text");
      expect(client.stop).not.toHaveBeenCalled();
      expect(stopButton().disabled).toBe(false);
    },
  );

  // T140: like `cli stop` of a stopped run, a second Stop shows the current state, no message.
  it("shows stopped and no message when Stop is pressed again after the run stopped", async () => {
    const { client, events } = setupRun(run(), () =>
      Promise.resolve(run({ state: RunState.Stopped })),
    );
    const source = await events();
    source.chunk(1, "partial");
    stopButton().click();
    await vi.waitFor(() => expect(stopButton().disabled).toBe(false));
    source.emit("state", { state: RunState.Stopped });
    expect(alertText()).toBe("");

    stopButton().click();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(state()).toContain("stopped");
    expect(output()).toBe("partial");
    expect(alertText()).toBe("");
    expect(alertText()).not.toMatch(/already ended/i);
    expect(client.stop).toHaveBeenCalledTimes(1);
  });

  it("shows stopped and no message when Stop is pressed on a run that already stopped", async () => {
    const { client, events } = setupRun(run({ state: RunState.Stopped }), () =>
      Promise.resolve(run({ state: RunState.Stopped })),
    );
    const source = await events();
    source.chunk(1, "stored");
    source.emit("state", { state: RunState.Stopped });
    stopButton().click();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(state()).toContain("stopped");
    expect(output()).toBe("stored");
    expect(alertText()).toBe("");
    expect(client.stop).not.toHaveBeenCalled();
  });

  it("shows stopped and no message on a second Stop after the stream is gone", async () => {
    const { client, events } = setupRun(run(), () =>
      Promise.resolve(run({ state: RunState.Stopped })),
    );
    const source = await events();
    source.chunk(1, "partial");
    source.fail(2);
    stopButton().click();
    await vi.waitFor(() => expect(state()).toContain("stopped"));
    await vi.waitFor(() => expect(stopButton().disabled).toBe(false));
    expect(alertText()).toBe("");

    stopButton().click();
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(state()).toContain("stopped");
    expect(alertText()).toBe("");
    expect(client.stop).toHaveBeenCalledTimes(1);
  });

  it("shows the state from the stop response when the stream is gone", async () => {
    const { events } = setupRun(run(), () => Promise.resolve(run({ state: RunState.Stopped })));
    const source = await events();
    source.chunk(1, "partial");
    source.fail(2);
    stopButton().click();
    await vi.waitFor(() => expect(state()).toContain("stopped"));
    expect(output()).toBe("partial");
  });

  it("shows the server reason when the run is not found", async () => {
    const { events } = setupRun(run(), () => Promise.resolve(problem(404, "Run not found.")));
    await events();
    stopButton().click();
    await vi.waitFor(() => expect(alertText()).toContain("Run not found."));
    expect(state()).toContain("running");
  });

  it("shows the server reason when the stop fails, and can try again", async () => {
    let calls = 0;
    const { client, events } = setupRun(run(), () => {
      calls += 1;
      return calls === 1
        ? Promise.resolve(problem(500, "The run could not be stopped. Try again."))
        : Promise.resolve(run({ state: RunState.Stopped }));
    });
    await events();
    stopButton().click();
    await vi.waitFor(() => expect(alertText()).toContain("could not be stopped"));
    expect(state()).toContain("running");
    await vi.waitFor(() => expect(stopButton().disabled).toBe(false));
    stopButton().click();
    await vi.waitFor(() => expect(alertText()).toBe(""));
    expect(client.stop).toHaveBeenCalledTimes(2);
  });

  it("shows a readable message when the API cannot be reached, and can try again", async () => {
    let calls = 0;
    const { client, events } = setupRun(run(), () => {
      calls += 1;
      return calls === 1
        ? Promise.reject(new TypeError("fetch failed"))
        : Promise.resolve(run({ state: RunState.Stopped }));
    });
    const source = await events();
    stopButton().click();
    await vi.waitFor(() => expect(alertText()).not.toBe(""));
    await vi.waitFor(() => expect(stopButton().disabled).toBe(false));
    stopButton().click();
    await vi.waitFor(() => expect(alertText()).toBe(""));
    source.emit("state", { state: RunState.Stopped });
    expect(state()).toContain("stopped");
    expect(client.stop).toHaveBeenCalledTimes(2);
  });
});
