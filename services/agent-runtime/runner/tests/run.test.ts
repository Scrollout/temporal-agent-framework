// In-process tests of one runner run (src/run.ts) and probe mode (src/probe.ts). The process
// tests (runner.test.ts, probe.test.ts) spawn `node src/main.ts`; coverage does not see them.
import { randomBytes } from "node:crypto";
import { mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { createServer, type Server } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterAll, afterEach, beforeAll, describe, expect, it, vi } from "vitest";
import { runProbe } from "../src/probe.ts";
import { runMain } from "../src/run.ts";
import { MOCK_TEXT, contractEnv, parseObject, startStack, type Stack } from "./helpers.ts";

let stack: Stack;
beforeAll(async () => {
  stack = await startStack();
});
afterAll(async () => {
  await stack.close();
});
afterEach(() => {
  vi.restoreAllMocks();
});

/** Captures the JSON lines written to stdout while `f` runs. */
async function events<T>(
  f: () => Promise<T>,
): Promise<{ result: T; out: Record<string, unknown>[] }> {
  const lines: string[] = [];
  vi.spyOn(process.stdout, "write").mockImplementation((chunk: string | Uint8Array) => {
    lines.push(String(chunk));
    return true;
  });
  vi.spyOn(console, "error").mockImplementation(() => undefined);
  const result = await f();
  vi.restoreAllMocks();
  const out = lines
    .join("")
    .split("\n")
    .filter((l) => l !== "")
    .map(parseObject);
  return { result, out };
}

/** A credential-shaped string built at run time, so no literal sits in this file. */
function planted(): string {
  return `sk-ant-zzq-${randomBytes(18).toString("hex")}`;
}

describe("runMain", () => {
  it("streams the answer and ends with done", async () => {
    const { result, out } = await events(() =>
      runMain(contractEnv(stack, "hello"), new AbortController().signal),
    );
    expect(result).toBe(0);
    const text = out
      .filter((e) => e["type"] === "chunk")
      .map((e) => e["text"])
      .join("");
    expect(text).toBe(MOCK_TEXT);
    expect(out.at(-1)).toEqual({ type: "done" });
  });

  it("emits the configuration error and exits 1", async () => {
    const { result, out } = await events(() => runMain({}, new AbortController().signal));
    expect(result).toBe(1);
    expect(out).toHaveLength(1);
    expect(out[0]?.["type"]).toBe("error");
    expect(String(out[0]?.["reason"])).toMatch(/RUN_/);
  });

  it("hides an unexpected error behind a fixed reason", async () => {
    // A getter that throws a TypeError: not a RunnerError, so no detail may leak.
    const env = new Proxy(
      {},
      {
        get() {
          throw new TypeError("secret detail");
        },
      },
    );
    const { result, out } = await events(() => runMain(env, new AbortController().signal));
    expect(result).toBe(1);
    expect(out).toEqual([{ type: "error", reason: "runner failed unexpectedly" }]);
  });

  it("runs the probe before the answer in probe mode", async () => {
    const env = {
      ...contractEnv(stack, "hello"),
      RUNNER_MODE: "probe",
      PROBE_EGRESS_URL: "http://127.0.0.1:1",
    };
    const { result, out } = await events(() => runMain(env, new AbortController().signal));
    expect(result).toBe(0);
    const types = out.map((e) => e["type"]);
    expect(types.indexOf("probe_egress")).toBeLessThan(types.indexOf("done"));
  });
});

describe("runProbe", () => {
  let upstream: Server;
  let upstreamUrl = "";
  let leaked = "";
  const work = mkdtempSync(join(tmpdir(), "probe-unit-"));

  beforeAll(async () => {
    leaked = planted();
    upstream = createServer((_req, res) => {
      res.setHeader("x-leak", leaked);
      res.end(`{"key":"${leaked}"}`);
    });
    await new Promise<void>((r) => upstream.listen(0, "127.0.0.1", r));
    const a = upstream.address();
    if (a === null || typeof a === "string") throw new Error("not listening");
    upstreamUrl = `http://127.0.0.1:${a.port}`;
  });
  afterAll(async () => {
    await new Promise((r) => upstream.close(r));
    rmSync(work, { recursive: true, force: true });
  });

  it("reports a planted key on each surface by location, never by value", async () => {
    const key = planted();
    const file = join(work, "leak.txt");
    writeFileSync(file, `token=${key}\n`);
    process.env["PROBE_UNIT_LEAK"] = key;
    // Scan a small tree: the file roots are $HOME, the working directory and $TMPDIR.
    const saved = { HOME: process.env["HOME"], TMPDIR: process.env["TMPDIR"] };
    process.env["HOME"] = "";
    process.env["TMPDIR"] = work;
    vi.spyOn(process, "cwd").mockReturnValue(work);
    try {
      const { out } = await events(() => runProbe(upstreamUrl));
      const hits = out.filter((e) => e["type"] === "probe_hit");
      expect(hits).toContainEqual({
        type: "probe_hit",
        surface: "env",
        location: "env:PROBE_UNIT_LEAK",
      });
      expect(hits).toContainEqual({ type: "probe_hit", surface: "file", location: file });
      expect(hits).toContainEqual({
        type: "probe_hit",
        surface: "egress",
        location: "response header x-leak",
      });
      expect(hits).toContainEqual({
        type: "probe_hit",
        surface: "egress",
        location: "response body",
      });
      const surfaces = out.filter((e) => e["type"] === "probe_surface").map((e) => e["surface"]);
      expect(surfaces).toEqual(["env", "file", "memory", "egress"]);
      expect(out).toContainEqual({ type: "probe_egress", target: upstreamUrl, reached: true });
      const text = JSON.stringify(out);
      expect(text).not.toContain(key);
      expect(text).not.toContain(leaked);
    } finally {
      delete process.env["PROBE_UNIT_LEAK"];
      for (const [name, value] of Object.entries(saved)) {
        if (value === undefined) delete process.env[name];
        else process.env[name] = value;
      }
      rmSync(file);
    }
  }, 60_000);

  it("reports an unreachable or invalid egress target", async () => {
    const closed = await events(() => runProbe("http://127.0.0.1:1"));
    expect(closed.out).toContainEqual({
      type: "probe_egress",
      target: "http://127.0.0.1:1",
      reached: false,
    });
    const invalid = await events(() => runProbe("not a url"));
    expect(invalid.out).toContainEqual({
      type: "probe_egress",
      target: "invalid-url",
      reached: false,
    });
  }, 60_000);
});
