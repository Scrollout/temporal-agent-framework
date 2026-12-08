// Runner process contract (internal-contracts.md section 4). Spawns `node src/main.ts`.
import { existsSync } from "node:fs";
import { join } from "node:path";
import { afterAll, beforeAll, beforeEach, describe, expect, it } from "vitest";
import {
  BACKENDS,
  MOCK_TEXT,
  RUN_TOKEN,
  contractEnv,
  messagesRequests,
  parseObject,
  promptFile,
  runRunner,
  startStack,
  tempDir,
  type RunResult,
  type Stack,
} from "./helpers.ts";

let stack: Stack;
const dir = tempDir();
const PROMPT = "Say something about unicorns, please.";

beforeAll(async () => {
  stack = await startStack();
});
afterAll(async () => {
  await stack.close();
});
beforeEach(async () => {
  stack.captured.length = 0;
  await stack.control("DELETE", "/_mock/behavior");
});

function noSecrets(r: RunResult): void {
  expect(r.stdout).not.toContain(RUN_TOKEN);
  expect(r.stderr).not.toContain(RUN_TOKEN);
}

function lastLine(r: RunResult): Record<string, unknown> | undefined {
  return r.lines[r.lines.length - 1];
}

describe.each(BACKENDS)("backend %s", (backend) => {
  describe("success path", () => {
    it("streams chunks then done and exits 0", async () => {
      const r = await runRunner(contractEnv(stack, promptFile(dir, PROMPT), backend), dir);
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
      await runRunner(contractEnv(stack, promptFile(dir, PROMPT), backend), dir);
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
      const env = contractEnv(stack, promptFile(dir, PROMPT), backend);
      const r = await runRunner(env, dir);
      expect(r.code).toBe(0);
      expect(existsSync(join(env["RUNNER_STATE_DIR"] ?? "", "config", ".claude.json"))).toBe(true);
    });

    it("only talks to ANTHROPIC_BASE_URL", async () => {
      await runRunner(contractEnv(stack, promptFile(dir, PROMPT), backend), dir);
      expect(stack.captured.length).toBeGreaterThan(0);
      expect(stack.captured.every((c) => c.path.startsWith("/v1/messages"))).toBe(true);
    });
  });

  describe("error paths", () => {
    for (const name of [
      "RUN_ID",
      "RUN_PROMPT_FILE",
      "ANTHROPIC_BASE_URL",
      "ANTHROPIC_API_KEY",
      "RUNNER_MODEL",
      "RUNNER_BACKEND",
    ]) {
      it(`missing ${name} gives an error line and a non-zero exit`, async () => {
        const env = contractEnv(stack, promptFile(dir, PROMPT), backend);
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

    it("missing prompt file gives an error line and a non-zero exit", async () => {
      const r = await runRunner(contractEnv(stack, `${dir}/does-not-exist.txt`, backend), dir);
      expect(r.code).not.toBe(0);
      expect(lastLine(r)?.["type"]).toBe("error");
      expect(String(lastLine(r)?.["reason"])).not.toBe("");
      expect(messagesRequests(stack)).toHaveLength(0);
      noSecrets(r);
    });

    it("401 tells the user to renew the credential", async () => {
      await stack.control("POST", "/_mock/fail", { count: 50, status: 401 });
      const r = await runRunner(contractEnv(stack, promptFile(dir, PROMPT), backend), dir);
      expect(r.code).not.toBe(0);
      const last = lastLine(r);
      expect(last?.["type"]).toBe("error");
      expect(String(last?.["reason"])).toMatch(/credential/i);
      expect(String(last?.["reason"])).toMatch(/renew/i);
      expect(r.lines.some((l) => l["type"] === "done")).toBe(false);
      noSecrets(r);
    }, 60_000);

    it("persistent 429 ends in a readable error within a bounded time", async () => {
      await stack.control("POST", "/_mock/rate-limit", { count: 50, retryAfterSeconds: 0 });
      const started = Date.now();
      const r = await runRunner(contractEnv(stack, promptFile(dir, PROMPT), backend), dir, 40_000);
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
      const r = await runRunner(contractEnv(stack, promptFile(dir, PROMPT), backend), dir, 40_000);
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
