// Test helpers: mock model behind a recording proxy, and the runner as a child process.
// The mock records only a body hash, so the proxy keeps the request bodies for assertions.
import { spawn } from "node:child_process";
import { request as httpRequest, createServer, type Server } from "node:http";
import { mkdtempSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createMockServer } from "../../../../tools/e2e/mock-model/src/server.ts";

export const MOCK_TEXT = "abcdefghij";
export const RUN_TOKEN = "rt_test_token_0123456789";
export const RUNNER_MAIN = join(import.meta.dirname, "..", "src", "main.ts");

export interface Captured {
  method: string;
  path: string;
  headers: Record<string, string | string[] | undefined>;
  body: string;
}

export interface Stack {
  baseUrl: string;
  mockUrl: string;
  captured: Captured[];
  /** If set: the proxy forwards the response up to this many text deltas, then sends nothing more. */
  stallAfterDeltas: number | undefined;
  /** If set: the proxy replaces the mock's stop reason `end_turn` with this one (e.g. `max_tokens`). */
  stopReason: string | undefined;
  /** If set: the proxy answers every request with this status and JSON body, as the broker does. */
  answer: { status: number; body: string } | undefined;
  control: (method: string, path: string, body?: unknown) => Promise<void>;
  close: () => Promise<void>;
}

function portOf(s: Server): number {
  const a = s.address();
  if (a === null || typeof a === "string") throw new Error("not listening");
  return a.port;
}

function listen(s: Server): Promise<void> {
  return new Promise((r) => s.listen(0, "127.0.0.1", r));
}

export async function startStack(): Promise<Stack> {
  const mock = createMockServer({
    host: "127.0.0.1",
    port: 0,
    text: MOCK_TEXT,
    chunks: 5,
    chunkDelayMs: 5,
  });
  await listen(mock);
  const mockPort = portOf(mock);
  const captured: Captured[] = [];
  const proxy = createServer((req, res) => {
    const parts: Buffer[] = [];
    req.on("data", (c: Buffer) => parts.push(c));
    req.on("end", () => {
      const body = Buffer.concat(parts);
      captured.push({
        method: req.method ?? "",
        path: req.url ?? "",
        headers: req.headers,
        body: body.toString("utf8"),
      });
      const answer = stack.answer;
      if (answer !== undefined) {
        res.writeHead(answer.status, { "content-type": "application/json" });
        res.end(answer.body);
        return;
      }
      const up = httpRequest(
        {
          host: "127.0.0.1",
          port: mockPort,
          method: req.method,
          path: req.url,
          headers: req.headers,
        },
        (ur) => {
          const stopReason = stack.stopReason;
          if (stopReason !== undefined) {
            // The body length changes: drop content-length (non-streamed replies).
            const headers = { ...ur.headers };
            delete headers["content-length"];
            res.writeHead(ur.statusCode ?? 502, headers);
            const from = '"stop_reason":"end_turn"';
            const to = `"stop_reason":${JSON.stringify(stopReason)}`;
            ur.on("data", (c: Buffer) => res.write(c.toString("utf8").replaceAll(from, to)));
            ur.on("end", () => res.end());
            return;
          }
          res.writeHead(ur.statusCode ?? 502, ur.headers);
          const limit = stack.stallAfterDeltas;
          if (limit === undefined) {
            ur.pipe(res);
            return;
          }
          // Stalled connection: open, but no bytes after `limit` deltas.
          let deltas = 0;
          ur.on("data", (c: Buffer) => {
            if (deltas >= limit) return;
            deltas += c.toString("utf8").split("event: content_block_delta").length - 1;
            res.write(c);
          });
        },
      );
      up.on("error", () => res.writeHead(502).end());
      up.end(body);
    });
  });
  await listen(proxy);
  const mockUrl = `http://127.0.0.1:${mockPort}`;
  const stack: Stack = {
    baseUrl: `http://127.0.0.1:${portOf(proxy)}`,
    mockUrl,
    captured,
    stallAfterDeltas: undefined,
    stopReason: undefined,
    answer: undefined,
    control: async (method, path, body) => {
      await fetch(`${mockUrl}${path}`, {
        method,
        headers: { "content-type": "application/json" },
        body: body === undefined ? undefined : JSON.stringify(body),
      });
    },
    close: async () => {
      proxy.closeAllConnections();
      mock.closeAllConnections();
      await Promise.all([new Promise((r) => proxy.close(r)), new Promise((r) => mock.close(r))]);
    },
  };
  return stack;
}

export function parseObject(text: string): Record<string, unknown> {
  const v: unknown = JSON.parse(text);
  if (typeof v !== "object" || v === null || Array.isArray(v)) {
    throw new Error(`not a JSON object: ${text}`);
  }
  return Object.fromEntries(Object.entries(v));
}

export interface RunResult {
  code: number | null;
  stdout: string;
  stderr: string;
  lines: Record<string, unknown>[];
}

export function tempDir(): string {
  return mkdtempSync(join(tmpdir(), "runner-test-"));
}

export interface RunnerProcess {
  /** Sends a signal to the runner process. */
  kill: (signal: NodeJS.Signals) => void;
  /** Resolves at the first `chunk` line on stdout. */
  firstChunk: Promise<void>;
  /** Resolves when the runner exits. `signal` is set if a signal ended it. */
  result: Promise<RunResult & { signal: NodeJS.Signals | null }>;
}

/** Starts `node src/main.ts` with only the given env (plus PATH). */
export function startRunner(
  env: Record<string, string>,
  cwd: string,
  timeoutMs = 30_000,
): RunnerProcess {
  const child = spawn(process.execPath, [RUNNER_MAIN], {
    cwd,
    env: { PATH: process.env["PATH"] ?? "", ...env },
    stdio: ["ignore", "pipe", "pipe"],
  });
  let stdout = "";
  let stderr = "";
  let onChunk: (() => void) | undefined;
  const firstChunk = new Promise<void>((r) => {
    onChunk = r;
  });
  child.stdout.on("data", (c: Buffer) => {
    stdout += c.toString("utf8");
    if (stdout.includes('{"type":"chunk"')) onChunk?.();
  });
  child.stderr.on("data", (c: Buffer) => (stderr += c.toString("utf8")));
  const result = new Promise<RunResult & { signal: NodeJS.Signals | null }>((resolve, reject) => {
    const timer = setTimeout(() => {
      child.kill("SIGKILL");
      reject(new Error(`runner did not exit within ${timeoutMs} ms`));
    }, timeoutMs);
    child.on("close", (code, signal) => {
      clearTimeout(timer);
      const lines = stdout
        .split("\n")
        .filter((l) => l !== "")
        .map((l) => parseObject(l));
      resolve({ code, signal, stdout, stderr, lines });
    });
    child.on("error", (e) => {
      clearTimeout(timer);
      reject(e);
    });
  });
  return { kill: (signal) => child.kill(signal), firstChunk, result };
}

/** Runs `node src/main.ts` with only the given env (plus PATH). A missing main.ts fails the run. */
export async function runRunner(
  env: Record<string, string>,
  cwd: string,
  timeoutMs = 30_000,
): Promise<RunResult> {
  return startRunner(env, cwd, timeoutMs).result;
}

/** The contract env for one run. */
export type Backend = "messages_api" | "agent_sdk";
export const BACKENDS: Backend[] = ["messages_api", "agent_sdk"];

export function contractEnv(
  stack: Stack,
  prompt: string,
  backend: Backend = "messages_api",
): Record<string, string> {
  return {
    RUN_ID: "run-test-1",
    RUN_PROMPT: prompt,
    ANTHROPIC_BASE_URL: stack.baseUrl,
    ANTHROPIC_API_KEY: RUN_TOKEN,
    RUNNER_MODEL: "claude-test-model",
    RUNNER_BACKEND: backend,
    ...(backend === "agent_sdk" ? { RUNNER_STATE_DIR: tempDir() } : {}),
  };
}

export function messagesRequests(stack: Stack): Captured[] {
  return stack.captured.filter((c) => c.method === "POST" && c.path.startsWith("/v1/messages"));
}
