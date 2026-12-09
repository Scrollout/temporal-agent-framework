// Start form (US1, FR-001, FR-002). Test-first stub (T047); T056 implements it.
// DOM contract (tests/run.test.ts, tests/e2e/): a <form> with a <textarea name="prompt"> and a
// submit <button>; validation and server messages go to an element with role="alert".
import type { Run, RunsClient } from "../api/client.js";

export interface StartViewDeps {
  client: Pick<RunsClient, "start">;
  onStarted: (run: Run) => void;
}

export function mountStartView(_root: HTMLElement, _deps: StartViewDeps): void {
  throw new Error("not implemented: start view (T056)");
}
