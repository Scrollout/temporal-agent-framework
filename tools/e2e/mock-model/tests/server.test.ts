import Anthropic from "@anthropic-ai/sdk";
import { spawnSync } from "node:child_process";
import { afterAll, beforeAll, beforeEach, describe, expect, it } from "vitest";
import { loadConfig } from "../src/config.ts";
import { createMockServer, type RecordedRequest } from "../src/server.ts";

const TEXT = "abcdefghij";
const cfg = { host: "127.0.0.1", port: 0, text: TEXT, chunks: 5, chunkDelayMs: 15 };
const server = createMockServer(cfg);
let base = "";
function addressPort(): number {
  const a = server.address();
  if (a === null || typeof a === "string") throw new Error("not listening");
  return a.port;
}

beforeAll(async () => {
  await new Promise<void>((r) => server.listen(0, "127.0.0.1", r));
  base = `http://127.0.0.1:${addressPort()}`;
});
afterAll(() => {
  server.close();
});
beforeEach(async () => {
  await fetch(`${base}/_mock/requests`, { method: "DELETE" });
  await fetch(`${base}/_mock/behavior`, { method: "DELETE" });
});

const post = (path: string, body: unknown, headers: Record<string, string> = {}) =>
  fetch(`${base}${path}`, {
    method: "POST",
    headers: { "content-type": "application/json", ...headers },
    body: JSON.stringify(body),
  });
const msg = { model: "m", max_tokens: 16, messages: [{ role: "user" as const, content: "hi" }] };
const recorded = async (): Promise<RecordedRequest[]> => {
  const raw: unknown = await (await fetch(`${base}/_mock/requests`)).json();
  const list = typeof raw === "object" && raw !== null && "requests" in raw ? raw.requests : [];
  return Array.isArray(list) ? list.map((r: RecordedRequest) => r) : [];
};

describe("streaming", () => {
  it("sends the Anthropic event sequence with text in parts", async () => {
    const r = await post("/v1/messages", { ...msg, stream: true });
    expect(r.headers.get("content-type")).toBe("text/event-stream");
    const events = [...(await r.text()).matchAll(/^event: (.+)$/gm)].map((m) => m[1]);
    expect(events[0]).toBe("message_start");
    expect(events[1]).toBe("content_block_start");
    expect(events.filter((e) => e === "content_block_delta")).toHaveLength(5);
    expect(events.slice(-3)).toEqual(["content_block_stop", "message_delta", "message_stop"]);
  });

  it("arrives over time, not in one write", async () => {
    const r = await post("/v1/messages", { ...msg, stream: true });
    const reader = r.body!.getReader();
    const times: number[] = [];
    let text = "";
    for (;;) {
      const { done, value } = await reader.read();
      if (done) break;
      text += new TextDecoder().decode(value);
      if (value.length > 0 && /content_block_delta/.test(new TextDecoder().decode(value)))
        times.push(Date.now());
    }
    expect(times.length).toBeGreaterThan(2);
    expect((times.at(-1) ?? 0) - (times[0] ?? 0)).toBeGreaterThanOrEqual(30);
    expect(text).toContain("message_stop");
  });

  it("is parsed by the official SDK, text equals the fixture", async () => {
    const client = new Anthropic({ baseURL: base, apiKey: "k", maxRetries: 0 });
    const parts: string[] = [];
    const stream = client.messages.stream(msg).on("text", (t) => parts.push(t));
    const final = await stream.finalMessage();
    expect(parts.length).toBe(5);
    expect(parts.join("")).toBe(TEXT);
    expect(final.stop_reason).toBe("end_turn");
  });

  it("reply override gives a long answer", async () => {
    await post("/_mock/reply", { text: "x".repeat(40), chunks: 20, chunkDelayMs: 0 });
    const body = await (await post("/v1/messages", { ...msg, stream: true })).text();
    expect(body.match(/^event: content_block_delta$/gm)).toHaveLength(20);
  });
});

describe("non-streaming", () => {
  it("returns a valid message", async () => {
    const client = new Anthropic({ baseURL: base, apiKey: "k", maxRetries: 0 });
    const m = await client.messages.create(msg);
    expect(m.content).toEqual([{ type: "text", text: TEXT }]);
    expect(m.stop_reason).toBe("end_turn");
  });
});

describe("failures on demand", () => {
  it("returns 429 with retry-after for the next N requests only", async () => {
    await post("/_mock/rate-limit", { count: 2, retryAfterSeconds: 7 });
    for (let i = 0; i < 2; i++) {
      const r = await post("/v1/messages", msg);
      expect(r.status).toBe(429);
      expect(r.headers.get("retry-after")).toBe("7");
      expect(await r.json()).toMatchObject({ type: "error", error: { type: "rate_limit_error" } });
    }
    expect((await post("/v1/messages", msg)).status).toBe(200);
  });

  it("returns 529 and 401 shaped errors", async () => {
    await post("/_mock/fail", { count: 1, status: 529 });
    const a = await post("/v1/messages", msg);
    expect(a.status).toBe(529);
    expect(await a.json()).toMatchObject({ error: { type: "overloaded_error" } });
    await post("/_mock/fail", { count: 1, status: 401 });
    const b = await post("/v1/messages", msg);
    expect(b.status).toBe(401);
    expect(await b.json()).toMatchObject({ error: { type: "authentication_error" } });
  });

  it("rejects a bad control request", async () => {
    expect((await post("/_mock/fail", { count: 1, status: 418 })).status).toBe(400);
  });
});

describe("request log", () => {
  it("records headers, path, and body hash, and resets", async () => {
    await post("/v1/messages", msg, { "x-api-key": "REAL-KEY", "anthropic-version": "2023-06-01" });
    const log = await recorded();
    expect(log).toHaveLength(1);
    expect(log[0]?.headers["x-api-key"]).toBe("REAL-KEY");
    expect(log[0]?.path).toBe("/v1/messages");
    expect(log[0]?.bodySha256).toMatch(/^[0-9a-f]{64}$/);
    expect(log[0]?.bodyBytes).toBe(JSON.stringify(msg).length);
    await fetch(`${base}/_mock/requests`, { method: "DELETE" });
    expect(await recorded()).toEqual([]);
  });

  it("does not record control or health calls, records failed requests", async () => {
    await fetch(`${base}/healthz`);
    await post("/_mock/rate-limit", { count: 1 });
    await post("/v1/messages", msg);
    expect(await recorded()).toHaveLength(1);
  });
});

describe("health and unknown paths", () => {
  it("serves /healthz and 404s others", async () => {
    expect((await fetch(`${base}/healthz`)).status).toBe(200);
    expect((await fetch(`${base}/nope`)).status).toBe(404);
  });
});

describe("startup guard", () => {
  const env = { MOCK_MODEL_LISTEN_HOST: "127.0.0.1", MOCK_MODEL_LISTEN_PORT: "0" };
  it("refuses without MOCK_MODEL_ALLOW=1", () => {
    expect(() => loadConfig(env)).toThrow(/MOCK_MODEL_ALLOW=1/);
    expect(() => loadConfig({ ...env, MOCK_MODEL_ALLOW: "yes" })).toThrow();
  });
  it("requires host and port", () => {
    expect(() => loadConfig({ MOCK_MODEL_ALLOW: "1", MOCK_MODEL_LISTEN_PORT: "1" })).toThrow(
      /HOST/,
    );
    expect(() => loadConfig({ MOCK_MODEL_ALLOW: "1", MOCK_MODEL_LISTEN_HOST: "h" })).toThrow(
      /PORT/,
    );
  });
  it("accepts a full config", () => {
    expect(loadConfig({ ...env, MOCK_MODEL_ALLOW: "1" }).chunks).toBe(5);
  });
  it("main exits non-zero without the guard", () => {
    const r = spawnSync("node", ["src/main.ts"], {
      env: { ...process.env, ...env, MOCK_MODEL_ALLOW: "" },
    });
    expect(r.status).toBe(1);
  });
});
