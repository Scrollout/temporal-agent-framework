import { describe, expect, it } from "vitest";
import { LIMIT_ENV, parseConfig } from "../src/config.ts";

const base = {
  RUN_ID: "r1",
  RUN_PROMPT: "p",
  ANTHROPIC_BASE_URL: "http://b",
  ANTHROPIC_API_KEY: "k",
  RUNNER_MODEL: "m",
  RUNNER_BACKEND: "messages_api",
};

describe("parseConfig", () => {
  it("accepts the contract env", () => {
    const r = parseConfig(base);
    expect(r.ok && r.config.probe).toBeUndefined();
  });
  it("names the missing variable", () => {
    const r = parseConfig({ ...base, RUNNER_MODEL: "" });
    expect(!r.ok && r.reason).toContain("RUNNER_MODEL");
  });
  it("names RUN_PROMPT when it is empty or blank", () => {
    for (const v of ["", "  \n"]) {
      const r = parseConfig({ ...base, RUN_PROMPT: v });
      expect(!r.ok && r.reason).toContain("RUN_PROMPT");
    }
  });
  it("names RUNNER_BACKEND when it is missing or invalid", () => {
    const missing = parseConfig({ ...base, RUNNER_BACKEND: "" });
    expect(!missing.ok && missing.reason).toContain("RUNNER_BACKEND");
    const bad = parseConfig({ ...base, RUNNER_BACKEND: "x" });
    expect(!bad.ok && bad.reason).toContain("RUNNER_BACKEND");
  });
  it("accepts agent_sdk", () => {
    const env = { ...base, RUNNER_BACKEND: "agent_sdk" };
    const r = parseConfig(env);
    expect(!r.ok && r.reason).toContain("RUNNER_STATE_DIR");
    expect(parseConfig({ ...env, RUNNER_STATE_DIR: "/s" }).ok).toBe(true);
  });
  it("probe mode needs PROBE_EGRESS_URL", () => {
    const r = parseConfig({ ...base, RUNNER_MODE: "probe" });
    expect(!r.ok && r.reason).toContain("PROBE_EGRESS_URL");
  });
  it("rejects an unknown mode", () => {
    expect(parseConfig({ ...base, RUNNER_MODE: "x" }).ok).toBe(false);
  });

  it("defaults the limits to the contract values", () => {
    const r = parseConfig(base);
    expect(r.ok && r.config.limits).toEqual({
      maxRequests: 5,
      retryWindowMs: 40_000,
      requestTimeoutMs: 30_000,
      idleMs: 60_000,
      maxAnswerTokens: 8192,
    });
  });
  it("reads the limits from the environment", () => {
    const r = parseConfig({
      ...base,
      RUNNER_MAX_REQUESTS: "3",
      RUNNER_RETRY_WINDOW_SECONDS: "20",
      RUNNER_REQUEST_TIMEOUT_SECONDS: "15",
      RUNNER_IDLE_TIMEOUT_SECONDS: "25",
      RUNNER_MAX_ANSWER_TOKENS: "777",
    });
    expect(r.ok && r.config.limits).toEqual({
      maxRequests: 3,
      retryWindowMs: 20_000,
      requestTimeoutMs: 15_000,
      idleMs: 25_000,
      maxAnswerTokens: 777,
    });
  });
  it("names an invalid limit variable", () => {
    for (const name of LIMIT_ENV) {
      for (const bad of ["0", "-1", "1.5", "abc", "1e3", " 7"]) {
        const r = parseConfig({ ...base, [name]: bad });
        expect(!r.ok && r.reason, `${name}=${bad}`).toContain(name);
      }
    }
  });
  it("needs an idle limit longer than the retry limit", () => {
    const r = parseConfig({
      ...base,
      RUNNER_RETRY_WINDOW_SECONDS: "60",
      RUNNER_IDLE_TIMEOUT_SECONDS: "60",
    });
    expect(!r.ok && r.reason).toContain("RUNNER_IDLE_TIMEOUT_SECONDS");
  });
});
