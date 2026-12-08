import { createHash, randomBytes } from "node:crypto";
import { createServer, type IncomingMessage, type Server, type ServerResponse } from "node:http";
import type { Config } from "./config.ts";

export interface RecordedRequest {
  time: string;
  method: string;
  path: string;
  headers: Record<string, string | string[] | undefined>;
  bodyBytes: number;
  bodySha256: string;
}

interface Failure {
  status: number;
  retryAfterSeconds: number;
}

interface Reply {
  text: string;
  chunks: number;
  chunkDelayMs: number;
}

const ERROR_TYPES: Record<number, string> = {
  401: "authentication_error",
  429: "rate_limit_error",
  529: "overloaded_error",
};
const MAX_BODY = 1024 * 1024;

function readBody(req: IncomingMessage): Promise<Buffer> {
  return new Promise((resolve, reject) => {
    const parts: Buffer[] = [];
    let size = 0;
    req.on("data", (c: Buffer) => {
      size += c.length;
      if (size > MAX_BODY) reject(new Error("body too large"));
      else parts.push(c);
    });
    req.on("end", () => resolve(Buffer.concat(parts)));
    req.on("error", reject);
  });
}

function parseObject(text: string): Record<string, unknown> {
  const v: unknown = JSON.parse(text === "" ? "{}" : text);
  return typeof v === "object" && v !== null ? Object.fromEntries(Object.entries(v)) : {};
}

function json(
  res: ServerResponse,
  status: number,
  body: unknown,
  extra: Record<string, string> = {},
) {
  res.writeHead(status, { "content-type": "application/json", ...extra });
  res.end(JSON.stringify(body));
}

function errorBody(status: number) {
  return {
    type: "error",
    error: { type: ERROR_TYPES[status] ?? "api_error", message: `mock model: ${status}` },
  };
}

function split(text: string, parts: number): string[] {
  const chars = Array.from(text);
  const n = Math.max(1, Math.min(parts, chars.length));
  const size = Math.ceil(chars.length / n);
  const out: string[] = [];
  for (let i = 0; i < chars.length; i += size) out.push(chars.slice(i, i + size).join(""));
  return out;
}

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));

function sse(res: ServerResponse, event: string, data: unknown) {
  res.write(`event: ${event}\ndata: ${JSON.stringify(data)}\n\n`);
}

function messageShell(model: string, id: string) {
  return {
    id,
    type: "message",
    role: "assistant",
    model,
    content: [] as unknown[],
    stop_reason: null as string | null,
    stop_sequence: null,
    usage: { input_tokens: 10, output_tokens: 1 },
  };
}

export function createMockServer(cfg: Config): Server {
  const log: RecordedRequest[] = [];
  let failures: Failure[] = [];
  let reply: Reply = { text: cfg.text, chunks: cfg.chunks, chunkDelayMs: cfg.chunkDelayMs };

  async function control(
    req: IncomingMessage,
    res: ServerResponse,
    path: string,
  ): Promise<boolean> {
    const method = req.method ?? "";
    if (path === "/healthz" && method === "GET") {
      json(res, 200, { status: "ok" });
    } else if (path === "/_mock/requests" && method === "GET") {
      json(res, 200, { requests: log });
    } else if (path === "/_mock/requests" && method === "DELETE") {
      log.length = 0;
      res.writeHead(204).end();
    } else if (path === "/_mock/behavior" && method === "DELETE") {
      failures = [];
      reply = { text: cfg.text, chunks: cfg.chunks, chunkDelayMs: cfg.chunkDelayMs };
      res.writeHead(204).end();
    } else if (
      (path === "/_mock/rate-limit" || path === "/_mock/fail" || path === "/_mock/reply") &&
      method === "POST"
    ) {
      let b: Record<string, unknown>;
      try {
        b = parseObject((await readBody(req)).toString("utf8"));
      } catch {
        json(res, 400, { error: "invalid JSON" });
        return true;
      }
      if (path === "/_mock/reply") {
        const text = typeof b["text"] === "string" && b["text"] !== "" ? b["text"] : reply.text;
        const chunks =
          typeof b["chunks"] === "number" && b["chunks"] >= 1
            ? Math.floor(b["chunks"])
            : reply.chunks;
        const d =
          typeof b["chunkDelayMs"] === "number" && b["chunkDelayMs"] >= 0
            ? b["chunkDelayMs"]
            : reply.chunkDelayMs;
        reply = { text, chunks, chunkDelayMs: d };
        json(res, 200, reply);
        return true;
      }
      const status = path === "/_mock/rate-limit" ? 429 : Number(b["status"]);
      const count = Number(b["count"]);
      if (!(status in ERROR_TYPES) || !Number.isInteger(count) || count < 1) {
        json(res, 400, { error: "count >= 1 required; status must be 401, 429 or 529" });
        return true;
      }
      const retry = typeof b["retryAfterSeconds"] === "number" ? b["retryAfterSeconds"] : 1;
      for (let i = 0; i < count; i++) failures.push({ status, retryAfterSeconds: retry });
      json(res, 200, { queued: failures.length });
    } else {
      return false;
    }
    return true;
  }

  async function messages(req: IncomingMessage, res: ServerResponse, body: Buffer) {
    const failure = failures.shift();
    if (failure) {
      const extra: Record<string, string> = {};
      if (failure.status !== 401) extra["retry-after"] = String(failure.retryAfterSeconds);
      json(res, failure.status, errorBody(failure.status), extra);
      return;
    }
    let parsed: Record<string, unknown> = {};
    try {
      parsed = parseObject(body.toString("utf8"));
    } catch {
      json(res, 400, {
        type: "error",
        error: { type: "invalid_request_error", message: "invalid JSON" },
      });
      return;
    }
    const model = typeof parsed["model"] === "string" ? parsed["model"] : "mock-model";
    const id = `msg_mock_${randomBytes(8).toString("hex")}`;
    const r = reply;
    if (parsed["stream"] !== true) {
      json(res, 200, {
        ...messageShell(model, id),
        content: [{ type: "text", text: r.text }],
        stop_reason: "end_turn",
        usage: { input_tokens: 10, output_tokens: Array.from(r.text).length },
      });
      return;
    }
    let closed = false;
    res.on("close", () => (closed = true));
    res.writeHead(200, {
      "content-type": "text/event-stream",
      "cache-control": "no-cache",
      connection: "keep-alive",
    });
    sse(res, "message_start", { type: "message_start", message: messageShell(model, id) });
    sse(res, "content_block_start", {
      type: "content_block_start",
      index: 0,
      content_block: { type: "text", text: "" },
    });
    sse(res, "ping", { type: "ping" });
    for (const part of split(r.text, r.chunks)) {
      if (r.chunkDelayMs > 0) await sleep(r.chunkDelayMs);
      if (closed) return;
      sse(res, "content_block_delta", {
        type: "content_block_delta",
        index: 0,
        delta: { type: "text_delta", text: part },
      });
    }
    sse(res, "content_block_stop", { type: "content_block_stop", index: 0 });
    sse(res, "message_delta", {
      type: "message_delta",
      delta: { stop_reason: "end_turn", stop_sequence: null },
      usage: { output_tokens: Array.from(r.text).length },
    });
    sse(res, "message_stop", { type: "message_stop" });
    res.end();
  }

  return createServer((req, res) => {
    void (async () => {
      const path = (req.url ?? "/").split("?")[0] ?? "/";
      if (await control(req, res, path)) return;
      const body = await readBody(req);
      log.push({
        time: new Date().toISOString(),
        method: req.method ?? "",
        path,
        headers: { ...req.headers },
        bodyBytes: body.length,
        bodySha256: createHash("sha256").update(body).digest("hex"),
      });
      if (req.method === "POST" && path === "/v1/messages") await messages(req, res, body);
      else
        json(res, 404, { type: "error", error: { type: "not_found_error", message: "not found" } });
    })().catch(() => {
      if (!res.headersSent) json(res, 500, errorBody(500));
      else res.end();
    });
  });
}
