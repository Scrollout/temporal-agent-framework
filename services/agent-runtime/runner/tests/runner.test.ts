// Runner process contract (internal-contracts.md section 4). Spawns `node src/main.ts`.
import { existsSync } from "node:fs";
import { join } from "node:path";
import { afterAll, beforeAll, beforeEach, describe, expect, it, vi } from "vitest";
import { streamAnswerSdk } from "../src/agent-sdk.ts";
import { RunnerError, streamAnswer, type Limits } from "../src/model.ts";
import {
  BACKENDS,
  MOCK_TEXT,
  RUN_TOKEN,
  contractEnv,
  messagesRequests,
  parseObject,
  runRunner,
  startRunner,
  startStack,
  tempDir,
  type Backend,
  type RunResult,
  type Stack,
} from "./helpers.ts";

let stack: Stack;
const dir = tempDir();
const PROMPT = "Say something about unicorns, please.";
/** Fixed body of a broker run-token rejection (internal-contracts.md section 3). */
const BROKER_REJECTED_BODY =
  '{"type":"error","error":{"type":"permission_error","message":"Run token rejected: the run reached its request limit, or its token expired or was revoked"}}';
const UPSTREAM_FORBIDDEN_BODY =
  '{"type":"error","error":{"type":"permission_error","message":"Your API key does not have permission to use the specified resource."}}';

beforeAll(async () => {
  stack = await startStack();
});
afterAll(async () => {
  await stack.close();
});
beforeEach(async () => {
  stack.captured.length = 0;
  stack.stallAfterDeltas = undefined;
  stack.stopReason = undefined;
  stack.answer = undefined;
  await stack.control("DELETE", "/_mock/behavior");
});

function noSecrets(r: RunResult): void {
  expect(r.stdout).not.toContain(RUN_TOKEN);
  expect(r.stderr).not.toContain(RUN_TOKEN);
}

function lastLine(r: RunResult): Record<string, unknown> | undefined {
  return r.lines[r.lines.length - 1];
}

interface InProcess {
  chunks: Record<string, unknown>[];
  error: string | undefined;
  ms: number;
}

/** Runs one backend in this process with shorter limits; collects the chunk lines it writes. */
async function runInProcess(backend: Backend, limits: Partial<Limits>): Promise<InProcess> {
  const env = contractEnv(stack, PROMPT, backend);
  const opts = {
    baseUrl: env["ANTHROPIC_BASE_URL"] ?? "",
    apiKey: env["ANTHROPIC_API_KEY"] ?? "",
    model: env["RUNNER_MODEL"] ?? "",
    prompt: PROMPT,
    stateDir: env["RUNNER_STATE_DIR"],
    limits,
  };
  const out: string[] = [];
  const spy = vi.spyOn(process.stdout, "write").mockImplementation((c: string | Uint8Array) => {
    out.push(String(c));
    return true;
  });
  vi.spyOn(console, "error").mockImplementation(() => undefined);
  const started = Date.now();
  let error: string | undefined;
  try {
    await (backend === "agent_sdk" ? streamAnswerSdk(opts) : streamAnswer(opts));
  } catch (e) {
    if (!(e instanceof RunnerError)) throw e;
    error = e.message;
  } finally {
    spy.mockRestore();
    vi.restoreAllMocks();
  }
  const chunks = out
    .join("")
    .split("\n")
    .filter((l) => l.startsWith("{"))
    .map((l) => parseObject(l))
    .filter((l) => l["type"] === "chunk");
  return { chunks, error, ms: Date.now() - started };
}

// Limits about 30 times shorter than the contract values; the answer lasts longer than all of them.
const SHORT: Partial<Limits> = { retryWindowMs: 1_500, requestTimeoutMs: 1_000, idleMs: 2_000 };
const LONG_TEXT = "0123456789abcdefghijklmnopqrstuv";
const LONG_REPLY = { text: LONG_TEXT, chunks: 16, chunkDelayMs: 250 }; // about 4 s

describe.each(BACKENDS)("backend %s", (backend) => {
  describe("limits (shorter limits injected)", () => {
    it("an answer longer than every limit completes with every chunk", async () => {
      // The idle limit also covers the start of the model request. agent_sdk: Claude Code sends its
      // first message after about 0.4 s, but after up to 2.2 s on a loaded runner, so an idle limit
      // of 2 s failed "stream stalled" in CI. The gaps between chunks stay below 0.4 s even then.
      // An idle limit of 5 s clears the start; the answer (32 chunks, about 6.4 s) lasts longer.
      const limits = { ...SHORT, idleMs: 5_000 };
      await stack.control("POST", "/_mock/reply", {
        text: LONG_TEXT,
        chunks: 32,
        chunkDelayMs: 200,
      });
      const r = await runInProcess(backend, limits);
      expect(r.error).toBeUndefined();
      expect(r.ms).toBeGreaterThan(limits.idleMs);
      expect(r.chunks.map((c) => c["seq"])).toEqual(r.chunks.map((_, i) => i + 1));
      expect(r.chunks.map((c) => c["text"]).join("")).toBe(LONG_TEXT);
    }, 30_000);

    it("a long answer after a 429 retry completes: the retry limit ends with the retries", async () => {
      // agent_sdk: Claude Code starts in 0.7-1.6 s and waits about 0.6 s before its retry
      // (it ignores `retry-after: 0`), so the first chunk comes at up to about 2.2 s. A 4 s retry
      // limit clears that; the answer (about 6 s) still lasts longer than every limit.
      const text = LONG_TEXT + LONG_TEXT.slice(0, 16); // 24 chunks of 2 characters
      const limits = { ...SHORT, retryWindowMs: 4_000, idleMs: 5_000 };
      await stack.control("POST", "/_mock/rate-limit", { count: 1, retryAfterSeconds: 0 });
      await stack.control("POST", "/_mock/reply", { ...LONG_REPLY, text, chunks: 24 });
      const r = await runInProcess(backend, limits);
      expect(r.error).toBeUndefined();
      expect(r.ms).toBeGreaterThan(limits.idleMs);
      expect(r.chunks.map((c) => c["text"]).join("")).toBe(text);
      expect(messagesRequests(stack)).toHaveLength(2);
    }, 30_000);

    for (const status of [429, 529]) {
      it(`persistent ${status} stops within the retry limit and at most 5 requests`, async () => {
        await stack.control("POST", "/_mock/fail", { count: 50, status, retryAfterSeconds: 1 });
        // As in production, the idle limit is longer than the retry limit. With idle 2 s, a slow
        // agent_sdk start (seen in CI) hit the idle limit first and failed "stream stalled".
        const r = await runInProcess(backend, { ...SHORT, retryWindowMs: 2_500, idleMs: 5_000 });
        expect(r.error).toMatch(new RegExp(`rate limit or overload \\(HTTP ${status}\\)`));
        expect(r.ms).toBeLessThan(2_500 + 3_000);
        expect(r.chunks).toHaveLength(0);
        const n = messagesRequests(stack).length;
        expect(n).toBeGreaterThanOrEqual(2);
        expect(n).toBeLessThanOrEqual(5);
      }, 30_000);
    }

    it("persistent 429 with no wait stops at 5 requests", async () => {
      await stack.control("POST", "/_mock/rate-limit", { count: 50, retryAfterSeconds: 0 });
      // As in production: the idle limit is longer than the CLI wait between retries.
      const r = await runInProcess(backend, { ...SHORT, retryWindowMs: 20_000, idleMs: 20_000 });
      expect(r.error).toMatch(/rate limit or overload/);
      expect(messagesRequests(stack).length).toBeLessThanOrEqual(5);
    }, 30_000);

    it("a stalled connection ends in an error after the idle limit", async () => {
      await stack.control("POST", "/_mock/reply", LONG_REPLY);
      stack.stallAfterDeltas = 1;
      const r = await runInProcess(backend, SHORT);
      expect(r.error).toMatch(/no data from the model for 2 s/);
      // agent_sdk: the Claude Code process takes some seconds to stop after the abort.
      expect(r.ms).toBeLessThan(2_000 + 5_000);
      expect(r.chunks.map((c) => c["text"]).join("")).not.toBe(LONG_TEXT);
    }, 30_000);
  });

  describe("success path", () => {
    it("streams chunks then done and exits 0", async () => {
      const r = await runRunner(contractEnv(stack, PROMPT, backend), dir);
      const chunks = r.lines.filter((l) => l["type"] === "chunk");
      expect(chunks.length).toBeGreaterThan(0);
      expect(chunks.map((c) => c["seq"])).toEqual(chunks.map((_, i) => i + 1));
      expect(chunks.map((c) => c["text"]).join("")).toBe(MOCK_TEXT);
      expect(r.lines.filter((l) => l["type"] === "done")).toHaveLength(1);
      expect(lastLine(r)).toEqual({ type: "done" });
      expect(r.lines.every((l) => l["type"] === "chunk" || l["type"] === "done")).toBe(true);
      expect(r.code).toBe(0);
      noSecrets(r);
    });

    it("sends the prompt, the run token and the model, and no tools", async () => {
      await runRunner(contractEnv(stack, PROMPT, backend), dir);
      const reqs = messagesRequests(stack);
      expect(reqs.length).toBeGreaterThan(0);
      for (const q of reqs) {
        expect(q.headers["x-api-key"]).toBe(RUN_TOKEN);
        expect(q.headers["authorization"]).toBeUndefined();
        expect(q.body).toContain(PROMPT);
        const body = parseObject(q.body);
        expect(body["model"]).toBe("claude-test-model");
        expect(body["tools"] ?? []).toEqual([]);
        expect(body["tool_choice"]).toBeUndefined();
      }
    });

    it("writes Claude Code state only under RUNNER_STATE_DIR (agent_sdk)", async () => {
      if (backend !== "agent_sdk") return;
      const env = contractEnv(stack, PROMPT, backend);
      const r = await runRunner(env, dir);
      expect(r.code).toBe(0);
      expect(existsSync(join(env["RUNNER_STATE_DIR"] ?? "", "config", ".claude.json"))).toBe(true);
    });

    it("only talks to ANTHROPIC_BASE_URL", async () => {
      await runRunner(contractEnv(stack, PROMPT, backend), dir);
      expect(stack.captured.length).toBeGreaterThan(0);
      expect(stack.captured.every((c) => c.path.startsWith("/v1/messages"))).toBe(true);
    });
  });

  describe("limits from the environment", () => {
    it("sends RUNNER_MAX_ANSWER_TOKENS as the answer-token cap", async () => {
      const env = { ...contractEnv(stack, PROMPT, backend), RUNNER_MAX_ANSWER_TOKENS: "777" };
      const r = await runRunner(env, dir);
      expect(r.code).toBe(0);
      const reqs = messagesRequests(stack);
      expect(reqs.length).toBeGreaterThan(0);
      for (const q of reqs) expect(parseObject(q.body)["max_tokens"]).toBe(777);
    });

    it("an answer cut at the cap ends in a readable error and keeps the chunks", async () => {
      stack.stopReason = "max_tokens";
      const env = { ...contractEnv(stack, PROMPT, backend), RUNNER_MAX_ANSWER_TOKENS: "777" };
      const r = await runRunner(env, dir);
      expect(r.code).not.toBe(0);
      const chunks = r.lines.filter((l) => l["type"] === "chunk");
      expect(chunks.map((c) => c["text"]).join("")).toBe(MOCK_TEXT);
      expect(lastLine(r)).toEqual({
        type: "error",
        reason: "The answer reached the maximum length of 777 tokens.",
      });
      expect(r.lines.some((l) => l["type"] === "done")).toBe(false);
      // agent_sdk: Claude Code asks the model to go on (at most 3 more requests) before the stop
      // takes effect. The runner writes none of that text.
      const n = messagesRequests(stack).length;
      expect(n).toBeGreaterThanOrEqual(1);
      expect(n).toBeLessThanOrEqual(backend === "agent_sdk" ? 4 : 1);
      noSecrets(r);
    }, 30_000);

    it("RUNNER_MAX_REQUESTS caps the requests on a persistent 429", async () => {
      await stack.control("POST", "/_mock/rate-limit", { count: 50, retryAfterSeconds: 0 });
      const env = { ...contractEnv(stack, PROMPT, backend), RUNNER_MAX_REQUESTS: "2" };
      const r = await runRunner(env, dir, 40_000);
      expect(lastLine(r)?.["type"]).toBe("error");
      expect(String(lastLine(r)?.["reason"])).toMatch(/rate limit or overload/);
      expect(messagesRequests(stack)).toHaveLength(2);
    }, 60_000);

    it("RUNNER_IDLE_TIMEOUT_SECONDS ends a stalled stream", async () => {
      await stack.control("POST", "/_mock/reply", LONG_REPLY);
      stack.stallAfterDeltas = 1;
      const env = {
        ...contractEnv(stack, PROMPT, backend),
        RUNNER_RETRY_WINDOW_SECONDS: "1",
        RUNNER_IDLE_TIMEOUT_SECONDS: "2",
      };
      const r = await runRunner(env, dir);
      expect(lastLine(r)).toEqual({
        type: "error",
        reason: "model stream stalled: no data from the model for 2 s",
      });
    }, 30_000);

    it("an invalid limit gives an error line that names it and sends no request", async () => {
      const env = { ...contractEnv(stack, PROMPT, backend), RUNNER_MAX_ANSWER_TOKENS: "0" };
      const r = await runRunner(env, dir);
      expect(r.code).not.toBe(0);
      expect(lastLine(r)?.["type"]).toBe("error");
      expect(String(lastLine(r)?.["reason"])).toContain("RUNNER_MAX_ANSWER_TOKENS");
      expect(messagesRequests(stack)).toHaveLength(0);
    });
  });

  describe("SIGTERM (pod deletion)", () => {
    it("SIGTERM during a stream ends the runner at once with an error line", async () => {
      await stack.control("POST", "/_mock/reply", LONG_REPLY);
      const p = startRunner(contractEnv(stack, PROMPT, backend), dir);
      await p.firstChunk;
      const sent = Date.now();
      p.kill("SIGTERM");
      const r = await p.result;
      // The runner handles SIGTERM itself: Node as PID 1 ignores it without a handler.
      expect(Date.now() - sent).toBeLessThan(1_000);
      expect(r.signal).toBeNull();
      expect(r.code).toBe(143);
      expect(lastLine(r)).toEqual({
        type: "error",
        reason: "runner stopped: the sandbox received SIGTERM",
      });
      expect(r.lines.some((l) => l["type"] === "done")).toBe(false);
      expect(r.lines.filter((l) => l["type"] === "chunk").length).toBeLessThan(LONG_REPLY.chunks);
      noSecrets(r);
    }, 30_000);
  });

  describe("error paths", () => {
    for (const name of [
      "RUN_ID",
      "RUN_PROMPT",
      "ANTHROPIC_BASE_URL",
      "ANTHROPIC_API_KEY",
      "RUNNER_MODEL",
      "RUNNER_BACKEND",
    ]) {
      it(`missing ${name} gives an error line and a non-zero exit`, async () => {
        const env = contractEnv(stack, PROMPT, backend);
        delete env[name];
        const r = await runRunner(env, dir);
        expect(r.code).not.toBe(0);
        const last = lastLine(r);
        expect(last?.["type"]).toBe("error");
        expect(String(last?.["reason"])).toContain(name);
        expect(r.lines.some((l) => l["type"] === "done")).toBe(false);
        noSecrets(r);
      });
    }

    it("RUN_PROMPT empty or blank gives an error line and a non-zero exit", async () => {
      for (const blank of ["", "  \n\t "]) {
        const env = contractEnv(stack, blank, backend);
        const r = await runRunner(env, dir);
        expect(r.code).not.toBe(0);
        expect(lastLine(r)?.["type"]).toBe("error");
        expect(String(lastLine(r)?.["reason"])).toContain("RUN_PROMPT");
        expect(messagesRequests(stack)).toHaveLength(0);
        noSecrets(r);
      }
    });

    it("401 tells the user to renew the credential", async () => {
      await stack.control("POST", "/_mock/fail", { count: 50, status: 401 });
      const r = await runRunner(contractEnv(stack, PROMPT, backend), dir);
      expect(r.code).not.toBe(0);
      const last = lastLine(r);
      expect(last?.["type"]).toBe("error");
      expect(String(last?.["reason"])).toMatch(/credential/i);
      expect(String(last?.["reason"])).toMatch(/renew/i);
      expect(r.lines.some((l) => l["type"] === "done")).toBe(false);
      noSecrets(r);
    }, 60_000);

    // T202: the broker answers a rejected run token (limit reached, expired, revoked) with 403 and
    // a fixed body (contract section 3). The credential is fine: the reason must not say "renew".
    it("a broker run-token rejection says the run reached its limit or its access expired", async () => {
      stack.answer = { status: 403, body: BROKER_REJECTED_BODY };
      const r = await runRunner(contractEnv(stack, PROMPT, backend), dir);
      expect(r.code).not.toBe(0);
      expect(lastLine(r)).toEqual({
        type: "error",
        reason: "The run reached its model request limit or its access expired. Start a new run.",
      });
      expect(r.lines.some((l) => l["type"] === "done")).toBe(false);
      expect(messagesRequests(stack)).toHaveLength(1);
      noSecrets(r);
    }, 60_000);

    it("an upstream 403 still tells the user to renew the credential", async () => {
      stack.answer = { status: 403, body: UPSTREAM_FORBIDDEN_BODY };
      const r = await runRunner(contractEnv(stack, PROMPT, backend), dir);
      expect(r.code).not.toBe(0);
      expect(String(lastLine(r)?.["reason"])).toMatch(/renew the credential/);
      noSecrets(r);
    }, 60_000);

    it("persistent 429 ends in a readable error within a bounded time", async () => {
      await stack.control("POST", "/_mock/rate-limit", { count: 50, retryAfterSeconds: 0 });
      const started = Date.now();
      const r = await runRunner(contractEnv(stack, PROMPT, backend), dir, 40_000);
      expect(Date.now() - started).toBeLessThan(40_000);
      expect(r.code).not.toBe(0);
      expect(lastLine(r)?.["type"]).toBe("error");
      expect(String(lastLine(r)?.["reason"])).not.toBe("");
      // bounded retries: the runner must not hammer the broker
      expect(messagesRequests(stack).length).toBeLessThanOrEqual(5);
      noSecrets(r);
    }, 60_000);

    it("a single 429 ends in done after a retry or in an error, never a hang", async () => {
      await stack.control("POST", "/_mock/rate-limit", { count: 1, retryAfterSeconds: 0 });
      const r = await runRunner(contractEnv(stack, PROMPT, backend), dir, 40_000);
      const last = lastLine(r);
      if (last?.["type"] === "done") {
        expect(r.code).toBe(0);
      } else {
        expect(last?.["type"]).toBe("error");
        expect(r.code).not.toBe(0);
      }
      noSecrets(r);
    }, 60_000);
  });
});
