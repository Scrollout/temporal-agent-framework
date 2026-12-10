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
// - messages in role="alert"; a declared `400` or `500` Problem shows its detail; after a
//   Problem for a later page, "More runs" stays and tries the same cursor again (T143);
// - if the first page fails (network error or Problem): a button "Try again" loads the first
//   page again; it goes away when the first page loads (T207, FR-007c);
// - a <form> with a field labelled "Run ID" and a submit button "Open run" (T133, FR-007a: open
//   a run by its identifier). Submit goes to "#/runs/{id}" with the id trimmed and URL-encoded.
//   An empty or blank id shows "Enter a run ID." and does not navigate. The view does not check
//   the id format: the run view shows the API's not-found message for an unknown id.
// Assumptions (not fixed elsewhere):
// - the view does not sort: the API returns newest first;
// - the view asks for one page at a time; a second click on "More runs" while a page loads is
//   ignored;
// - the run-ID form works while the list loads, if it is empty, and if it fails to load.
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
  window.location.hash = "#/runs";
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
const retryButton = () =>
  Array.from(root.querySelectorAll("button")).find((b) => b.textContent?.trim() === "Try again");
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

  // T143: `GET /v1/runs` also declares a `500` Problem (FR-007a, T134).
  it("shows the server reason if the API answers with a 500 Problem", async () => {
    setup(() =>
      Promise.resolve({
        type: "about:blank",
        title: "Internal Server Error",
        status: 500,
        detail: "The runs could not be listed. Try again.",
      }),
    );
    await vi.waitFor(() => expect(alertText()).toBe("The runs could not be listed. Try again."));
    expect(rows()).toHaveLength(0);
  });

  it("shows a 500 Problem for a later page and lets the user try 'More runs' again", async () => {
    let calls = 0;
    const { client } = setup(() => {
      calls += 1;
      if (calls === 1) return Promise.resolve({ items: [NEWEST], nextCursor: "c1" });
      if (calls === 2)
        return Promise.resolve({
          type: "about:blank",
          title: "Internal Server Error",
          status: 500,
          detail: "The runs could not be listed. Try again.",
        });
      return Promise.resolve({ items: [OLDEST] });
    });
    await vi.waitFor(() => expect(moreButton()).toBeDefined());
    moreButton()?.click();
    await vi.waitFor(() => expect(alertText()).toBe("The runs could not be listed. Try again."));
    expect(rows()).toHaveLength(1);
    await vi.waitFor(() => expect(moreButton()?.disabled).toBe(false));

    moreButton()?.click();
    await vi.waitFor(() => expect(rows()).toHaveLength(2));
    expect(client.list).toHaveBeenCalledTimes(3);
    expect(client.list.mock.calls[2]?.[0]?.cursor).toBe("c1");
    expect(rowLinks().map((l) => l.text)).toEqual([NEWEST.id, OLDEST.id]);
    expect(alertText()).toBe("");
    expect(moreButton()).toBeUndefined();
  });

  // T207 (FR-007c): a failed first page offers a retry in the view.
  it("lets the user try the first page again after a network error", async () => {
    let calls = 0;
    const { client } = setup(() => {
      calls += 1;
      if (calls === 1) return Promise.reject(new TypeError("fetch failed"));
      return Promise.resolve({ items: [NEWEST] });
    });
    await vi.waitFor(() => expect(retryButton()).toBeDefined());
    expect(alertText()).toBe("Cannot load the runs. Try again.");
    expect(moreButton()).toBeUndefined();

    retryButton()?.click();
    await vi.waitFor(() => expect(rows()).toHaveLength(1));
    expect(client.list).toHaveBeenCalledTimes(2);
    expect(client.list.mock.calls[1]?.[0]?.cursor).toBeUndefined();
    expect(alertText()).toBe("");
    expect(retryButton()).toBeUndefined();
  });

  it("lets the user try the first page again after a 500 Problem", async () => {
    let calls = 0;
    const { client } = setup(() => {
      calls += 1;
      if (calls === 1)
        return Promise.resolve({
          type: "about:blank",
          title: "Internal Server Error",
          status: 500,
          detail: "The runs could not be listed. Try again.",
        });
      return Promise.resolve({ items: [], nextCursor: undefined });
    });
    await vi.waitFor(() => expect(retryButton()).toBeDefined());
    expect(alertText()).toBe("The runs could not be listed. Try again.");

    retryButton()?.click();
    await vi.waitFor(() => expect(root.textContent).toContain("No runs yet."));
    expect(client.list).toHaveBeenCalledTimes(2);
    expect(alertText()).toBe("");
    expect(retryButton()).toBeUndefined();
  });

  it("ignores a second click on 'Try again' while the first page loads", async () => {
    let calls = 0;
    let release: ((page: RunPage) => void) | undefined;
    const { client } = setup(() => {
      calls += 1;
      if (calls === 1) return Promise.reject(new TypeError("fetch failed"));
      return new Promise<RunPage>((resolve) => {
        release = resolve;
      });
    });
    await vi.waitFor(() => expect(retryButton()).toBeDefined());
    retryButton()?.click();
    retryButton()?.click();
    expect(client.list).toHaveBeenCalledTimes(2);
    release?.({ items: [NEWEST] });
    await vi.waitFor(() => expect(rows()).toHaveLength(1));
  });

  it("does not offer 'Try again' if a later page fails", async () => {
    let calls = 0;
    setup(() => {
      calls += 1;
      if (calls === 1) return Promise.resolve({ items: [NEWEST], nextCursor: "c1" });
      return Promise.reject(new TypeError("fetch failed"));
    });
    await vi.waitFor(() => expect(moreButton()).toBeDefined());
    moreButton()?.click();
    await vi.waitFor(() => expect(alertText()).toBe("Cannot load more runs. Try again."));
    expect(retryButton()).toBeUndefined();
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

const idField = () => root.querySelector<HTMLInputElement>('form input[name="runId"]');
const openButton = () =>
  Array.from(root.querySelectorAll<HTMLButtonElement>("form button")).find(
    (b) => b.textContent?.trim() === "Open run",
  );

function openId(value: string): void {
  const field = idField();
  if (field === null) throw new Error("no run ID field");
  field.value = value;
  openButton()?.click();
}

describe("open a run by its ID", () => {
  it("shows a field labelled 'Run ID' and an 'Open run' submit button", () => {
    setup(() => new Promise<RunPage>(() => {}));
    const field = idField();
    expect(field).not.toBeNull();
    expect(field?.labels?.[0]?.textContent?.trim()).toBe("Run ID");
    expect(openButton()?.type).toBe("submit");
  });

  it("opens the run view of the entered ID, trimmed", () => {
    setup(() => Promise.resolve({ items: [] }));
    openId(`  ${NEWEST.id}\n`);
    expect(window.location.hash).toBe(`#/runs/${NEWEST.id}`);
  });

  it("encodes the ID in the URL", () => {
    setup(() => Promise.resolve({ items: [] }));
    openId("a b/c#d");
    expect(window.location.hash).toBe("#/runs/a%20b%2Fc%23d");
  });

  it("opens an ID that is not in the list; the run view shows if it is unknown", async () => {
    setup(() => Promise.resolve({ items: [NEWEST] }));
    await vi.waitFor(() => expect(rows()).toHaveLength(1));
    openId("not-a-run");
    expect(window.location.hash).toBe("#/runs/not-a-run");
  });

  it("shows a message and stays on the list if the ID is empty or blank", async () => {
    setup(() => Promise.resolve({ items: [NEWEST] }));
    await vi.waitFor(() => expect(rows()).toHaveLength(1));
    for (const value of ["", "   \t"]) {
      openId(value);
      expect(window.location.hash).toBe("#/runs");
      expect(alertText()).toBe("Enter a run ID.");
    }
    expect(rows()).toHaveLength(1);
  });

  it("works if the list cannot be loaded", async () => {
    setup(() => Promise.reject(new TypeError("fetch failed")));
    await vi.waitFor(() => expect(alertText()).not.toBe(""));
    openId(MIDDLE.id);
    expect(window.location.hash).toBe(`#/runs/${MIDDLE.id}`);
  });
});
