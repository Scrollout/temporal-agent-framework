// Runs the `cli` binary (apps/cli, contracts/internal-contracts.md §5) for the browser tests that
// drive both clients (quickstart scenarios 6 and 7).
//
// Configuration (environment):
// - E2E_CLI: the command that starts the CLI, split on whitespace, without quoting, e.g.
//   `apps/cli/target/debug/cli` or `/usr/local/bin/cli --api-url http://127.0.0.1:8081`.
//   The CLI takes the API base URL only from configuration (environment or flag): put the flag in
//   E2E_CLI, or set the CLI's own variable. The test passes its whole environment to the CLI.
// If E2E_CLI is missing: the tests that use it fail with a message (no silent skip).
//
// Output: `--output json` prints JSON lines (FR-009). The line shapes are fixed in
// contracts/internal-contracts.md §5; each line has a `type`:
// - `{"type":"run",...Run}`: the started Run (`run` only, first line);
// - `{"type":"chunk","seq":N,"text":"..."}`: an output chunk (`seq` orders chunks, drops repeats);
// - `{"type":"state","state":"...","failureReason"?}`: a state; the last one is the final state.
//   `follow` of a running run prints a `running` state line first.
// Exit codes: 0 completed (also list, and get of a running run), 2 stopped, 3 failed,
// 1 usage, configuration, API, or connection error (contracts/internal-contracts.md §5).
import { spawn, type ChildProcess } from "node:child_process";

export function cliCommand(): string[] {
  const value = process.env["E2E_CLI"]?.trim();
  if (value === undefined || value === "") {
    throw new Error("Set E2E_CLI to the cli command (see tests/e2e/support/cli.ts).");
  }
  return value.split(/\s+/);
}

function asRecord(line: string): Record<string, unknown> | undefined {
  try {
    const value: unknown = JSON.parse(line);
    if (typeof value !== "object" || value === null || Array.isArray(value)) return undefined;
    return Object.fromEntries(Object.entries(value));
  } catch {
    return undefined;
  }
}

export class CliProcess {
  readonly lines: string[] = [];
  stderr = "";
  // The exit code, or null if a signal ended the process.
  readonly exited: Promise<number | null>;
  private readonly child: ChildProcess;
  private exitCode: number | null | undefined;
  private partial = "";

  constructor(args: string[]) {
    const [command, ...prefix] = cliCommand();
    if (command === undefined) throw new Error("E2E_CLI is empty.");
    this.child = spawn(command, [...prefix, ...args], {
      env: process.env,
      stdio: ["ignore", "pipe", "pipe"],
    });
    this.child.stdout?.setEncoding("utf8");
    this.child.stdout?.on("data", (data: string) => {
      const parts = (this.partial + data).split("\n");
      this.partial = parts.pop() ?? "";
      this.lines.push(...parts.filter((l) => l.trim() !== ""));
    });
    this.child.stderr?.setEncoding("utf8");
    this.child.stderr?.on("data", (data: string) => {
      this.stderr += data;
    });
    this.exited = new Promise((resolve, reject) => {
      this.child.on("error", reject);
      this.child.on("close", (code) => {
        if (this.partial.trim() !== "") this.lines.push(this.partial);
        this.partial = "";
        this.exitCode = code;
        resolve(code);
      });
    });
  }

  get running(): boolean {
    return this.exitCode === undefined;
  }

  kill(): void {
    if (this.running) this.child.kill("SIGTERM");
  }

  private records(): Record<string, unknown>[] {
    return this.lines.map(asRecord).filter((r) => r !== undefined);
  }

  private ofType(type: string): Record<string, unknown>[] {
    return this.records().filter((r) => r["type"] === type);
  }

  runId(): string | undefined {
    for (const record of this.ofType("run")) {
      if (typeof record["id"] === "string") return record["id"];
    }
    return undefined;
  }

  // The output text from the chunk lines, in `seq` order, each `seq` once.
  text(): string {
    const bySeq = new Map<number, string>();
    let order = 0;
    for (const record of this.ofType("chunk")) {
      const text = record["text"];
      if (typeof text !== "string") continue;
      order += 1;
      const seq = typeof record["seq"] === "number" ? record["seq"] : order;
      if (!bySeq.has(seq)) bySeq.set(seq, text);
    }
    return [...bySeq.entries()]
      .toSorted(([a], [b]) => a - b)
      .map(([, text]) => text)
      .join("");
  }

  // The states of the state lines, in order.
  states(): string[] {
    return this.ofType("state")
      .map((r) => r["state"])
      .filter((s): s is string => typeof s === "string");
  }

  lastState(): string | undefined {
    return this.states().at(-1);
  }

  describe(): string {
    return `cli stdout:\n${this.lines.join("\n")}\ncli stderr:\n${this.stderr}`;
  }
}

// Runs the CLI to the end and returns its exit code; for cleanup and one-shot commands.
export async function runCli(args: string[]): Promise<number | null> {
  return new CliProcess(args).exited;
}
