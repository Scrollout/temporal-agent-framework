// Control client for the mock model server (tools/e2e/mock-model/README.md, T028).
// Browser tests use it to set the answer and to check that the run called the mock model.
import { expect, type APIRequestContext } from "@playwright/test";

export interface MockReply {
  text: string;
  chunks: number;
  chunkDelayMs: number;
}

export interface RecordedRequest {
  method: string;
  path: string;
}

function isRequestLog(value: unknown): value is { requests: RecordedRequest[] } {
  if (typeof value !== "object" || value === null || !("requests" in value)) return false;
  const { requests } = value;
  return (
    Array.isArray(requests) &&
    requests.every(
      (r: unknown) =>
        typeof r === "object" &&
        r !== null &&
        "method" in r &&
        typeof r.method === "string" &&
        "path" in r &&
        typeof r.path === "string",
    )
  );
}

export function mockModelUrl(): string {
  const value = process.env["E2E_MOCK_MODEL_URL"]?.trim();
  if (value === undefined || value === "") {
    throw new Error("Set E2E_MOCK_MODEL_URL (see playwright.config.ts).");
  }
  return value.replace(/\/+$/, "");
}

export class MockModel {
  private readonly base = mockModelUrl();

  constructor(private readonly request: APIRequestContext) {}

  // Clear queued failures, the custom answer, and the request log.
  async reset(): Promise<void> {
    const behavior = await this.request.delete(`${this.base}/_mock/behavior`);
    expect(behavior.ok(), "reset mock model behavior").toBe(true);
    const log = await this.request.delete(`${this.base}/_mock/requests`);
    expect(log.ok(), "clear mock model request log").toBe(true);
  }

  async reply(reply: MockReply): Promise<void> {
    const response = await this.request.post(`${this.base}/_mock/reply`, { data: reply });
    expect(response.ok(), "set mock model reply").toBe(true);
  }

  async requests(): Promise<RecordedRequest[]> {
    const response = await this.request.get(`${this.base}/_mock/requests`);
    expect(response.ok(), "read mock model request log").toBe(true);
    const body: unknown = await response.json();
    if (!isRequestLog(body)) throw new Error("mock model returned an unexpected request log");
    return body.requests;
  }
}
