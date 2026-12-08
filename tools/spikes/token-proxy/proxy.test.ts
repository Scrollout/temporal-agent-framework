import { test } from "node:test";
import assert from "node:assert/strict";
import { createServer } from "node:http";
import type { AddressInfo } from "node:net";
import { createProxy } from "./proxy.ts";

async function setup(type: "api-key" | "oauth") {
  let seen: Record<string, string | string[] | undefined> = {};
  const upstream = createServer((req, res) => {
    seen = req.headers;
    res.writeHead(200, { "content-type": "text/event-stream" });
    res.write("data: one\n\n");
    setTimeout(() => res.end("data: two\n\n"), 50);
  });
  await new Promise<void>((r) => upstream.listen(0, "127.0.0.1", r));
  const logs: string[] = [];
  const proxy = createProxy({ upstream: `http://127.0.0.1:${(upstream.address() as AddressInfo).port}`, runToken: "run-token-dummy", credential: "REAL-SECRET-VALUE", type, oauthBeta: "oauth-test", log: (l) => logs.push(l) });
  await new Promise<void>((r) => proxy.listen(0, "127.0.0.1", r));
  const base = `http://127.0.0.1:${(proxy.address() as AddressInfo).port}`;
  return { base, logs, seen: () => seen, close: () => { proxy.close(); upstream.close(); } };
}

test("api-key: swaps x-api-key, streams, logs no values", async () => {
  const s = await setup("api-key");
  const r = await fetch(`${s.base}/v1/messages`, { method: "POST", headers: { "x-api-key": "run-token-dummy", "anthropic-version": "2023-06-01" }, body: "{}" });
  assert.equal(await r.text(), "data: one\n\ndata: two\n\n");
  assert.equal(s.seen()["x-api-key"], "REAL-SECRET-VALUE");
  assert.equal(s.seen()["authorization"], undefined);
  assert.ok(!s.logs.join("\n").includes("REAL-SECRET-VALUE") && !s.logs.join("\n").includes("run-token-dummy"));
  s.close();
});

test("oauth: bearer + beta header, accepts bearer run token, removes x-api-key", async () => {
  const s = await setup("oauth");
  await fetch(`${s.base}/v1/messages`, { method: "POST", headers: { authorization: "Bearer run-token-dummy", "anthropic-beta": "x-beta" }, body: "{}" }).then((r) => r.text());
  assert.equal(s.seen()["authorization"], "Bearer REAL-SECRET-VALUE");
  assert.equal(s.seen()["x-api-key"], undefined);
  assert.equal(s.seen()["anthropic-beta"], "x-beta,oauth-test");
  s.close();
});

test("bad run token -> 401, never forwarded", async () => {
  const s = await setup("oauth");
  const r = await fetch(`${s.base}/v1/messages`, { method: "POST", headers: { "x-api-key": "wrong" }, body: "{}" });
  assert.equal(r.status, 401);
  assert.deepEqual(s.seen(), {});
  s.close();
});
