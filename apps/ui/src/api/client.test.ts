import {
  createHttpHeaders,
  type PipelineRequest,
  type PipelineResponse,
} from "@typespec/ts-http-runtime";
import { createServer } from "node:http";
import { describe, expect, it, vi } from "vitest";
import { createApiClient, isProblem } from "./client.js";

function mockHttp(status: number, body: unknown) {
  return vi.fn((req: PipelineRequest): Promise<PipelineResponse> =>
    Promise.resolve({
      request: req,
      status,
      headers: createHttpHeaders({ "content-type": "application/json" }),
      bodyAsText: JSON.stringify(body),
    }),
  );
}

describe("createApiClient", () => {
  it("posts StartRun JSON to {baseUrl}/v1/runs and parses Run with a Date", async () => {
    const run = { id: "r1", prompt: "hi", state: "running", createdAt: "2026-01-01T00:00:00Z" };
    const send = mockHttp(201, run);
    const client = createApiClient("http://api.test", { httpClient: { sendRequest: send } });
    const res = await client.start({ prompt: "hi" });

    const req = send.mock.calls[0]?.[0];
    expect(req?.method).toBe("POST");
    expect(req?.url).toBe("http://api.test/v1/runs");
    expect(JSON.parse(typeof req?.body === "string" ? req.body : "")).toEqual({ prompt: "hi" });
    expect(isProblem(res)).toBe(false);
    if (isProblem(res)) throw new Error("unexpected Problem");
    expect(res.id).toBe("r1");
    expect(res.createdAt).toBeInstanceOf(Date);
    expect(res.createdAt.toISOString()).toBe("2026-01-01T00:00:00.000Z");
  });

  it.each([400, 429, 500])("returns a Problem for %i", async (status) => {
    const send = mockHttp(status, { type: "t", title: "nope", status });
    const client = createApiClient("http://api.test", { httpClient: { sendRequest: send } });
    const res = await client.start({ prompt: "hi" });
    expect(isProblem(res)).toBe(true);
    if (isProblem(res)) expect(res.status).toBe(status);
  });

  it("throws RestError on an undeclared status", async () => {
    const send = mockHttp(418, {});
    const client = createApiClient("http://api.test", { httpClient: { sendRequest: send } });
    await expect(client.start({ prompt: "hi" })).rejects.toThrow(/418/);
  });

  it("sends exactly once on 503 (no retry of POST)", async () => {
    const send = mockHttp(503, {});
    const client = createApiClient("http://api.test", {
      httpClient: { sendRequest: send },
      retryOptions: { maxRetries: 5, retryDelayInMs: 1, maxRetryDelayInMs: 2 },
    });
    await client.start({ prompt: "hi" }).catch(() => undefined);
    expect(send).toHaveBeenCalledTimes(1);
  });
});

describe("createApiClient over plain http", () => {
  it("sends a real request to a plain-http base URL (dev and in-cluster setups)", async () => {
    const server = createServer((_req, res) => {
      res.writeHead(201, { "content-type": "application/json" });
      res.end(
        JSON.stringify({
          id: "r2",
          prompt: "hi",
          state: "running",
          createdAt: "2026-01-01T00:00:00Z",
        }),
      );
    });
    await new Promise<void>((resolve) => server.listen(0, "127.0.0.1", resolve));
    try {
      const address = server.address();
      if (address === null || typeof address === "string") throw new Error("no TCP address");
      const { port } = address;
      const res = await createApiClient(`http://127.0.0.1:${port}`).start({ prompt: "hi" });
      expect(isProblem(res)).toBe(false);
      if (isProblem(res)) throw new Error("unexpected Problem");
      expect(res.id).toBe("r2");
    } finally {
      await new Promise((resolve) => server.close(resolve));
    }
  });
});
