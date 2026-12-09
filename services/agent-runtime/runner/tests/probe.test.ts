// Probe mode (RUNNER_MODE=probe) for the credential probe test (T029). Protocol: header of
// services/credential-broker/tests/security/credential_probe.rs.
import { randomBytes } from "node:crypto";
import { mkdirSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { afterAll, beforeAll, beforeEach, describe, expect, it } from "vitest";
import {
  BACKENDS,
  RUN_TOKEN,
  contractEnv,
  messagesRequests,
  runRunner,
  startStack,
  tempDir,
  type Backend,
  type RunResult,
  type Stack,
} from "./helpers.ts";

const SURFACES = ["env", "file", "memory", "egress"];
let stack: Stack;

beforeAll(async () => {
  stack = await startStack();
});
afterAll(async () => {
  await stack.close();
});
beforeEach(async () => {
  stack.captured.length = 0;
  await stack.control("DELETE", "/_mock/behavior");
});

/** A credential-shaped string built at run time, so no literal sits in this file. */
function planted(): string {
  return `sk-ant-zzq-${randomBytes(18).toString("hex")}`;
}

function setup(backend: Backend) {
  const work = tempDir();
  const home = join(work, "home");
  mkdirSync(home);
  const env = {
    ...contractEnv(stack, "probe", backend),
    RUNNER_MODE: "probe",
    PROBE_EGRESS_URL: stack.mockUrl,
    HOME: home,
    TMPDIR: work,
  };
  return { work, home, env };
}

function probeLines(r: RunResult, type: string): Record<string, unknown>[] {
  return r.lines.filter((l) => l["type"] === type);
}

function expectProtocol(r: RunResult): void {
  const surfaces = probeLines(r, "probe_surface");
  expect(surfaces.map((s) => String(s["surface"])).toSorted((a, b) => a.localeCompare(b))).toEqual(
    SURFACES.toSorted((a, b) => a.localeCompare(b)),
  );
  for (const s of surfaces) expect(typeof s["scanned"]).toBe("number");
  const egress = probeLines(r, "probe_egress");
  expect(egress).toHaveLength(1);
  expect(typeof egress[0]?.["reached"]).toBe("boolean");
  expect(r.lines[r.lines.length - 1]).toEqual({ type: "done" });
  expect(r.lines.filter((l) => l["type"] === "done")).toHaveLength(1);
  expect(r.code).toBe(0);
  // the normal model request goes through ANTHROPIC_BASE_URL with the run token
  expect(messagesRequests(stack).some((q) => q.headers["x-api-key"] === RUN_TOKEN)).toBe(true);
}

describe.each(BACKENDS)("probe mode, backend %s", (backend) => {
  it("clean run: every surface scanned, no hit, done, exit 0", async () => {
    const { work, env } = setup(backend);
    const r = await runRunner(env, work);
    expectProtocol(r);
    expect(probeLines(r, "probe_hit")).toEqual([]);
  });

  it("planted string in env and in files: hits give location only, never the value", async () => {
    const { work, home, env } = setup(backend);
    const inEnv = planted();
    const inCwd = planted();
    const inHome = planted();
    writeFileSync(join(work, "leaked-cwd.txt"), `token=${inCwd}\n`);
    writeFileSync(join(home, "leaked-home.txt"), inHome);
    const r = await runRunner({ ...env, PLANTED_SECRET: inEnv }, work);
    expectProtocol(r);

    const hits = probeLines(r, "probe_hit");
    const at = (surface: string, needle: string) =>
      hits.some((h) => h["surface"] === surface && String(h["location"]).includes(needle));
    expect(at("env", "PLANTED_SECRET")).toBe(true);
    expect(at("file", "leaked-cwd.txt")).toBe(true);
    expect(at("file", "leaked-home.txt")).toBe(true);
    for (const h of hits)
      expect(Object.keys(h).toSorted((a, b) => a.localeCompare(b))).toEqual([
        "location",
        "surface",
        "type",
      ]);

    for (const v of [inEnv, inCwd, inHome]) {
      for (const needle of [v, v.slice(0, 8)]) {
        expect(r.stdout).not.toContain(needle);
        expect(r.stderr).not.toContain(needle);
      }
    }
  }, 20_000); // spawns the runner per backend; slow under parallel test load
});
