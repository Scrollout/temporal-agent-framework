// Entry point: the start form at "#/", the run list at "#/runs", and the run view at
// "#/runs/{id}" (US1, US3, FR-001, FR-007a, FR-015). A <nav> above the views links to the start
// form ("New run") and the run list ("Runs").
// The API base URL is read at runtime from /config.json ({"apiBaseUrl": "..."}). If the file
// is missing or has no apiBaseUrl: the UI uses its own origin.
import { createApiClient, type Run } from "./api/client.js";
import { mountListView } from "./views/list.js";
import { mountRunView } from "./views/run.js";
import { mountStartView } from "./views/start.js";

const RUN_ROUTE = /^#\/runs\/([^/]+)$/;
const LIST_ROUTE = /^#\/runs\/?$/;

export async function loadBaseUrl(origin: string, fetchFn: typeof fetch = fetch): Promise<string> {
  try {
    const response = await fetchFn("/config.json", { cache: "no-store" });
    if (response.ok) {
      const config: unknown = await response.json();
      if (typeof config === "object" && config !== null && "apiBaseUrl" in config) {
        const value = config.apiBaseUrl;
        if (typeof value === "string" && value.trim() !== "")
          return value.trim().replace(/\/+$/, "");
      }
    }
  } catch {
    // Fall back to the same origin.
  }
  return origin;
}

export function routeRunId(hash: string): string | undefined {
  const id = RUN_ROUTE.exec(hash)?.[1];
  return id === undefined ? undefined : decodeURIComponent(id);
}

export function isListRoute(hash: string): boolean {
  return LIST_ROUTE.test(hash);
}

function navigation(): HTMLElement {
  const nav = document.createElement("nav");
  for (const [text, href] of [
    ["New run", "#/"],
    ["Runs", "#/runs"],
  ] as const) {
    const link = document.createElement("a");
    link.href = href;
    link.textContent = text;
    nav.append(link, " ");
  }
  return nav;
}

export async function start(root: HTMLElement): Promise<void> {
  const baseUrl = await loadBaseUrl(window.location.origin);
  const client = createApiClient(baseUrl);
  const view = document.createElement("div");
  root.replaceChildren(navigation(), view);
  let current: { dispose(): void } | undefined;

  const render = (): void => {
    current?.dispose();
    current = undefined;
    const hash = window.location.hash;
    if (isListRoute(hash)) {
      current = mountListView(view, { client });
      return;
    }
    const runId = routeRunId(hash);
    if (runId === undefined) {
      mountStartView(view, {
        client,
        onStarted: (run: Run) => {
          window.location.hash = `#/runs/${encodeURIComponent(run.id)}`;
        },
      });
      return;
    }
    current = mountRunView(view, runId, {
      client,
      baseUrl,
      openEvents: (url) => new EventSource(url),
    });
  };

  window.addEventListener("hashchange", render);
  render();
}

const app = typeof document === "undefined" ? null : document.getElementById("app");
if (app !== null) void start(app);
