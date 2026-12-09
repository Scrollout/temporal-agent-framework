import { describe, expect, it } from "vitest";
import { parseConfig } from "../src/config.ts";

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
});
