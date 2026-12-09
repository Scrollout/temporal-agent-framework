// @vitest-environment jsdom
//
// UI tests for the run list view (T072, US3).
// Source: spec.md US3 (acceptance 2 and 3), FR-007a (list newest first with id, state, start
// time; open a run from the list); data-model.md Run.id (UUID v7, newest first); api/v1
// openapi.yaml `GET /v1/runs` → RunPage {items: RunSummary[], nextCursor?} (cursor paging).
//
// DOM contract the view must meet (tests/e2e/cross_client.spec.ts uses it too):
// - a <table> with one row per run in the order the API returns (newest first);
// - each row: a link with the run id as text to "#/runs/{id}", the state, and the start time
//   in a <time> element with the ISO time in its datetime attribute;
// - if there are no runs: a message and a link "Start a new run" to "#/";
// - if the page has a nextCursor: a button "More runs" that appends the next page;
// - messages in role="alert"; a declared `400` Problem shows its detail.
// Assumptions (not fixed elsewhere):
// - the view does not sort: the API returns newest first;
// - the view asks for one page at a time; a second click on "More runs" while a page loads is
//   ignored.
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";
import {
  RunState,
  type Problem,
  type RunPage,
  type RunsClient,
  type RunSummary,
} from "../src/api/client.js";
import { mountListView } from "../src/views/list.js";

function summary(id: string, state: RunState, createdAt: string): RunSummary {
  return { id, state, createdAt: new Date(createdAt) };
}

const NEWEST = summary(
  "0193a5b2-7c00-7000-8000-000000000003",
  RunState.Running,
  "2026-12-09T10:02:00Z",
);
const MIDDLE = summary(
  "0193a5b2-7c00-7000-8000-000000000002",
  RunState.Stopped,
  "2026-12-09T10:01:00Z",
);
const OLDEST = summary(
  "0193a5b2-7c00-7000-8000-000000000001",
  RunState.Completed,
  "2026-12-09T10:00:00Z",
);

let root: HTMLElement;

beforeEach(() => {
  root = document.createElement("div");
  document.body.append(root);
});

afterEach(() => {
  root.remove();
});

type ListOptions = Parameters<RunsClient["list"]>[0];
type ListFn = (options?: ListOptions) => Promise<RunPage | Problem>;

function setup(list: ListFn) {
  const client = { list: vi.fn(list) };
  const handle = mountListView(root, { client });
  return { client, handle };
}

const rows = () => Array.from(root.querySelectorAll("tbody tr"));
const alertText = () => root.querySelector('[role="alert"]')?.textContent?.trim() ?? "";
const moreButton = () =>
  Array.from(root.querySelectorAll("button")).find((b) => b.textContent?.trim() === "More runs");

function rowLinks(): { text: string; href: string }[] {
  return rows().map((row) => {
    const link = row.querySelector("a");
    return { text: link?.textContent?.trim() ?? "", href: link?.getAttribute("href") ?? "" };
  });
}

describe("run list", () => {
  it("lists the runs in the order the API returns, with id, state and start time", async () => {
    setup(() => Promise.resolve({ items: [NEWEST, MIDDLE, OLDEST] }));
    await vi.waitFor(() => expect(rows()).toHaveLength(3));

    expect(rowLinks().map((l) => l.text)).toEqual([NEWEST.id, MIDDLE.id, OLDEST.id]);
    const [first] = rows();
    expect(first?.textContent).toContain("running");
    expect(first?.querySelector("time")?.getAttribute("datetime")).toBe("2026-12-09T10:02:00.000Z");
    expect(first?.querySelector("time")?.textContent?.trim()).not.toBe("");
    expect(rows()[1]?.textContent).toContain("stopped");
    expect(rows()[2]?.textContent).toContain("completed");
    expect(alertText()).toBe("");
  });

  it("links each run to its run view", async () => {
    setup(() =>
      Promise.resolve({
        items: [NEWEST, summary("a b/c", RunState.Failed, "2026-12-09T09:00:00Z")],
      }),
    );
    await vi.waitFor(() => expect(rows()).toHaveLength(2));
    expect(rowLinks().map((l) => l.href)).toEqual([`#/runs/${NEWEST.id}`, "#/runs/a%20b%2Fc"]);
  });

  it("asks for the first page without a cursor", async () => {
    const { client } = setup(() => Promise.resolve({ items: [] }));
    await vi.waitFor(() => expect(client.list).toHaveBeenCalledTimes(1));
    expect(client.list.mock.calls[0]?.[0]?.cursor).toBeUndefined();
  });

  it("shows a message and a link to the start form if there are no runs", async () => {
    setup(() => Promise.resolve({ items: [] }));
    await vi.waitFor(() => expect(root.querySelector('a[href="#/"]')).not.toBeNull());
    expect(root.querySelector('a[href="#/"]')?.textContent?.trim()).toBe("Start a new run");
    expect(rows()).toHaveLength(0);
    expect(moreButton()).toBeUndefined();
  });

  it("shows no 'More runs' button on the last page", async () => {
    setup(() => Promise.resolve({ items: [NEWEST] }));
    await vi.waitFor(() => expect(rows()).toHaveLength(1));
    expect(moreButton()).toBeUndefined();
  });

  it("appends the next page with the cursor, then hides the button on the last page", async () => {
    const { client } = setup((options) =>
      Promise.resolve(
        options?.cursor === "c1"
          ? { items: [OLDEST] }
          : { items: [NEWEST, MIDDLE], nextCursor: "c1" },
      ),
    );
    await vi.waitFor(() => expect(moreButton()).toBeDefined());
    moreButton()?.click();

    await vi.waitFor(() => expect(rows()).toHaveLength(3));
    expect(client.list).toHaveBeenCalledTimes(2);
    expect(client.list.mock.calls[1]?.[0]?.cursor).toBe("c1");
    expect(rowLinks().map((l) => l.text)).toEqual([NEWEST.id, MIDDLE.id, OLDEST.id]);
    expect(moreButton()).toBeUndefined();
  });

  it("ignores a second click on 'More runs' while a page loads", async () => {
    let release: ((page: RunPage) => void) | undefined;
    const { client } = setup((options) =>
      options?.cursor === undefined
        ? Promise.resolve({ items: [NEWEST], nextCursor: "c1" })
        : new Promise<RunPage>((resolve) => {
            release = resolve;
          }),
    );
    await vi.waitFor(() => expect(moreButton()).toBeDefined());
    moreButton()?.click();
    moreButton()?.click();
    expect(client.list).toHaveBeenCalledTimes(2);
    release?.({ items: [OLDEST] });
    await vi.waitFor(() => expect(rows()).toHaveLength(2));
  });

  it("shows a readable message if the API cannot be reached", async () => {
    setup(() => Promise.reject(new TypeError("fetch failed")));
    await vi.waitFor(() => expect(alertText()).not.toBe(""));
    expect(rows()).toHaveLength(0);
  });

  it("shows the server reason if the API answers with a Problem", async () => {
    setup(() =>
      Promise.resolve({
        type: "about:blank",
        title: "Bad Request",
        status: 400,
        detail: "The cursor is not valid.",
      }),
    );
    await vi.waitFor(() => expect(alertText()).toBe("The cursor is not valid."));
    expect(rows()).toHaveLength(0);
  });

  it("keeps the rows and lets the user try 'More runs' again if a later page fails", async () => {
    let calls = 0;
    setup(() => {
      calls += 1;
      if (calls === 1) return Promise.resolve({ items: [NEWEST], nextCursor: "c1" });
      if (calls === 2) return Promise.reject(new TypeError("fetch failed"));
      return Promise.resolve({ items: [OLDEST] });
    });
    await vi.waitFor(() => expect(moreButton()).toBeDefined());
    moreButton()?.click();
    await vi.waitFor(() => expect(alertText()).not.toBe(""));
    expect(rows()).toHaveLength(1);

    moreButton()?.click();
    await vi.waitFor(() => expect(rows()).toHaveLength(2));
    expect(alertText()).toBe("");
  });

  it("shows run ids as text, never as HTML", async () => {
    setup(() =>
      Promise.resolve({ items: [summary("<b>x</b>", RunState.Running, "2026-12-09T09:00:00Z")] }),
    );
    await vi.waitFor(() => expect(rows()).toHaveLength(1));
    expect(root.querySelector("tbody b")).toBeNull();
    expect(rowLinks()[0]?.text).toBe("<b>x</b>");
  });

  it("does not render a page that arrives after dispose", async () => {
    let release: ((page: RunPage) => void) | undefined;
    const { handle } = setup(
      () =>
        new Promise<RunPage>((resolve) => {
          release = resolve;
        }),
    );
    handle.dispose();
    release?.({ items: [NEWEST] });
    await new Promise((resolve) => setTimeout(resolve, 0));
    expect(rows()).toHaveLength(0);
  });
});
