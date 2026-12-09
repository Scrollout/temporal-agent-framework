// @vitest-environment jsdom
//
// Unit tests for the entry point (T102): runtime config, hash routing, view switching.
// Source: Constitution VII, spec.md US1/AC1, FR-015.
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

type StartDeps = { onStarted: (run: { id: string }) => void };
type RunDeps = { baseUrl: string };
const mountStartView = vi.fn<(root: HTMLElement, deps: StartDeps) => void>();
const mountRunView = vi.fn<(root: HTMLElement, id: string, deps: RunDeps) => unknown>();
vi.mock("../src/views/start.js", () => ({ mountStartView }));
vi.mock("../src/views/run.js", () => ({ mountRunView }));

const { loadBaseUrl, routeRunId, start } = await import("../src/main.js");

const ORIGIN = "http://ui.test";

function fetchReturning(body: () => Promise<unknown>, ok = true): typeof fetch {
  return (): Promise<Response> =>
    Promise.resolve(
      Object.defineProperties(new Response(), {
        ok: { value: ok },
        json: { value: body },
      }),
    );
}

const rejectingFetch = (): Promise<Response> => Promise.reject(new Error("network"));

describe("loadBaseUrl", () => {
  it("uses apiBaseUrl and trims trailing slashes", async () => {
    const fetchFn = fetchReturning(async () => ({ apiBaseUrl: " http://api.test// " }));
    expect(await loadBaseUrl(ORIGIN, fetchFn)).toBe("http://api.test");
  });

  it("falls back to the origin if config.json is missing", async () => {
    expect(
      await loadBaseUrl(
        ORIGIN,
        fetchReturning(async () => ({}), false),
      ),
    ).toBe(ORIGIN);
  });

  it("falls back to the origin if the request fails", async () => {
    expect(await loadBaseUrl(ORIGIN, rejectingFetch)).toBe(ORIGIN);
  });

  it("falls back to the origin if the body is not JSON", async () => {
    const fetchFn = fetchReturning(async () => {
      throw new SyntaxError("bad json");
    });
    expect(await loadBaseUrl(ORIGIN, fetchFn)).toBe(ORIGIN);
  });

  it("falls back to the origin if apiBaseUrl is absent, blank, or not a string", async () => {
    for (const config of [{}, { apiBaseUrl: "  " }, { apiBaseUrl: 3 }, null, "text"]) {
      expect(
        await loadBaseUrl(
          ORIGIN,
          fetchReturning(async () => config),
        ),
      ).toBe(ORIGIN);
    }
  });
});

describe("routeRunId", () => {
  it("returns none for the start route", () => {
    expect(routeRunId("#/")).toBeUndefined();
    expect(routeRunId("")).toBeUndefined();
    expect(routeRunId("#/runs/")).toBeUndefined();
    expect(routeRunId("#/runs/a/b")).toBeUndefined();
  });

  it("returns the decoded run id", () => {
    expect(routeRunId("#/runs/abc-123")).toBe("abc-123");
    expect(routeRunId("#/runs/a%20b")).toBe("a b");
  });
});

// Resolves after jsdom fires the hashchange event for the new hash.
async function navigate(hash: string): Promise<void> {
  if (window.location.hash === hash) return;
  const fired = new Promise<void>((resolve) =>
    window.addEventListener("hashchange", () => resolve(), { once: true }),
  );
  window.location.hash = hash;
  await fired;
}

describe("start", () => {
  const dispose = vi.fn();
  const listeners: EventListener[] = [];
  let root: HTMLElement;

  beforeEach(async () => {
    root = document.createElement("div");
    mountStartView.mockReset();
    mountRunView.mockReset().mockReturnValue({ dispose });
    dispose.mockReset();
    await navigate("#/");
    const add = window.addEventListener.bind(window);
    vi.spyOn(window, "addEventListener").mockImplementation((type, listener, options) => {
      if (type === "hashchange" && typeof listener === "function") listeners.push(listener);
      add(type, listener, options);
    });
    vi.stubGlobal(
      "fetch",
      fetchReturning(() => Promise.resolve({ apiBaseUrl: "http://api.test" })),
    );
  });

  afterEach(() => {
    for (const listener of listeners.splice(0)) window.removeEventListener("hashchange", listener);
    vi.restoreAllMocks();
    vi.unstubAllGlobals();
  });

  it("shows the start view at #/", async () => {
    await start(root);
    expect(mountStartView).toHaveBeenCalledTimes(1);
    expect(mountRunView).not.toHaveBeenCalled();
  });

  it("opens the run view after onStarted", async () => {
    await start(root);
    mountStartView.mock.calls[0]?.[1].onStarted({ id: "run 1" });
    expect(window.location.hash).toBe("#/runs/run%201");
    await vi.waitFor(() => expect(mountRunView).toHaveBeenCalledTimes(1));
    expect(mountRunView.mock.calls[0]?.[1]).toBe("run 1");
    expect(mountRunView.mock.calls[0]?.[2].baseUrl).toBe("http://api.test");
  });

  it("opens the run view directly on reload at #/runs/{id}", async () => {
    await navigate("#/runs/abc");
    await start(root);
    expect(mountStartView).not.toHaveBeenCalled();
    expect(mountRunView.mock.calls[0]?.[1]).toBe("abc");
  });

  it("disposes the previous run view on hashchange", async () => {
    await navigate("#/runs/abc");
    await start(root);
    await navigate("#/");
    expect(dispose).toHaveBeenCalledTimes(1);
    expect(mountStartView).toHaveBeenCalledTimes(1);
  });
});
