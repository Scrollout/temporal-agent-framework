import {
  createHttpHeaders,
  type PipelineRequest,
  type PipelineResponse,
} from "@typespec/ts-http-runtime";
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

  it.each([400, 429])("returns a Problem for %i", async (status) => {
    const send = mockHttp(status, { type: "t", title: "nope", status });
    const client = createApiClient("http://api.test", { httpClient: { sendRequest: send } });
    const res = await client.start({ prompt: "hi" });
    expect(isProblem(res)).toBe(true);
    if (isProblem(res)) expect(res.status).toBe(status);
  });

  it("throws RestError on an undeclared status", async () => {
    const send = mockHttp(500, {});
    const client = createApiClient("http://api.test", { httpClient: { sendRequest: send } });
    await expect(client.start({ prompt: "hi" })).rejects.toThrow(/500/);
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
