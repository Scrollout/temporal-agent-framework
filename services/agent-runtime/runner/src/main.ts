// Sandbox runner (internal-contracts.md section 4). Run: node src/main.ts
import { emit } from "./emit.ts";
import { runMain } from "./run.ts";

/** Exit code after SIGTERM: 128 + 15, as a shell reports a process ended by SIGTERM. */
const SIGTERM_EXIT = 143;
const SIGTERM_REASON = "runner stopped: the sandbox received SIGTERM";

// agent-runtime deletes the sandbox pod on stop (pod.rs, 10 s grace). Node runs as PID 1 in the
// image and PID 1 ignores SIGTERM without a handler: abort the model request and exit at once.
const stop = new AbortController();
process.once("SIGTERM", () => {
  stop.abort();
  emit({ type: "error", reason: SIGTERM_REASON });
  process.exit(SIGTERM_EXIT);
});

process.exitCode = await runMain(process.env, stop.signal);
