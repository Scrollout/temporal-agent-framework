// Entry point: the start form at "#/" and the run view at "#/runs/{id}" (US1, FR-001, FR-015).
// The API base URL is read at runtime from /config.json ({"apiBaseUrl": "..."}). If the file
// is missing or has no apiBaseUrl: the UI uses its own origin.
import { createApiClient, type Run } from "./api/client.js";
import { mountRunView, type RunViewHandle } from "./views/run.js";
import { mountStartView } from "./views/start.js";

const RUN_ROUTE = /^#\/runs\/([^/]+)$/;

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

export async function start(root: HTMLElement): Promise<void> {
  const baseUrl = await loadBaseUrl(window.location.origin);
  const client = createApiClient(baseUrl);
  let current: RunViewHandle | undefined;

  const render = (): void => {
    current?.dispose();
    current = undefined;
    const runId = routeRunId(window.location.hash);
    if (runId === undefined) {
      mountStartView(root, {
        client,
        onStarted: (run: Run) => {
          window.location.hash = `#/runs/${encodeURIComponent(run.id)}`;
        },
      });
      return;
    }
    current = mountRunView(root, runId, {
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
