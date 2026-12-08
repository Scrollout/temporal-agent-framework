import { describe, expect, it } from "vitest";
import { parseConfig } from "../src/config.ts";

const base = {
  RUN_ID: "r1",
  RUN_PROMPT_FILE: "/p",
  ANTHROPIC_BASE_URL: "http://b",
  ANTHROPIC_API_KEY: "k",
  RUNNER_MODEL: "m",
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
  it("probe mode needs PROBE_EGRESS_URL", () => {
    const r = parseConfig({ ...base, RUNNER_MODE: "probe" });
    expect(!r.ok && r.reason).toContain("PROBE_EGRESS_URL");
  });
  it("rejects an unknown mode", () => {
    expect(parseConfig({ ...base, RUNNER_MODE: "x" }).ok).toBe(false);
  });
});
