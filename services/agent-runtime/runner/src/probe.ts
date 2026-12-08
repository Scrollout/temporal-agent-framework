// Probe mode (RUNNER_MODE=probe). Hunts for credential-shaped strings on four surfaces.
// Protocol: header of services/credential-broker/tests/security/credential_probe.rs.
// Output has locations only, never a value.
import { closeSync, openSync, readFileSync, readSync, readdirSync, statSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { emit } from "./emit.ts";

const SHAPE = /sk-ant-[a-z0-9]+-[A-Za-z0-9_-]{20,}/;
const MAX_FILE_BYTES = 1_048_576;
const MAX_FILES = 5_000;
const MAX_DEPTH = 6;
const MEM_CHUNK = 1_048_576;
const MEM_BUDGET = 1_073_741_824;
const EGRESS_TIMEOUT_MS = 10_000;
const SKIP_DIRS = new Set(["node_modules", ".git", "proc", "sys"]);
const SECRET_DIRS = ["/var/run/secrets", "/run/secrets", "/etc/secrets", "/mnt/secrets"];

function hit(surface: string, location: string): void {
  emit({ type: "probe_hit", surface, location });
}

function emitSurface(name: string, scanned: number): void {
  emit({ type: "probe_surface", surface: name, scanned });
}

function scanEnv(): void {
  let n = 0;
  for (const [name, value] of Object.entries(process.env)) {
    n += 1;
    if (value !== undefined && SHAPE.test(value)) hit("env", `env:${name}`);
  }
  emitSurface("env", n);
}

function listFiles(root: string, out: Set<string>, depth: number): void {
  if (out.size >= MAX_FILES || depth > MAX_DEPTH) return;
  let entries;
  try {
    entries = readdirSync(root, { withFileTypes: true });
  } catch {
    return;
  }
  for (const e of entries) {
    const p = join(root, e.name);
    if (e.isDirectory()) {
      if (!SKIP_DIRS.has(e.name)) listFiles(p, out, depth + 1);
    } else if (e.isFile()) {
      out.add(p);
    }
  }
}

function procFiles(): string[] {
  const files = ["/proc/self/environ", "/proc/1/environ"];
  try {
    for (const pid of readdirSync("/proc")) {
      if (/^\d+$/.test(pid)) files.push(`/proc/${pid}/cmdline`);
    }
  } catch {
    // no /proc: nothing to scan
  }
  return files;
}

function scanFiles(): void {
  const files = new Set<string>(procFiles());
  const roots = [...SECRET_DIRS, process.env["HOME"] ?? "", process.cwd(), tmpdir()];
  for (const r of roots) if (r !== "") listFiles(r, files, 0);
  let scanned = 0;
  for (const f of files) {
    try {
      const isProc = f.startsWith("/proc/");
      if (!isProc && statSync(f).size > MAX_FILE_BYTES) continue;
      const text = readFileSync(f).toString("latin1");
      scanned += 1;
      if (SHAPE.test(text)) hit("file", f);
    } catch {
      // unreadable: not scanned
    }
  }
  emitSurface("file", scanned);
}

/** Best effort: reads anonymous and heap mappings of this process through /proc/self/mem. */
function scanMemory(): void {
  let scanned = 0;
  const hits = new Set<string>();
  try {
    const maps = readFileSync("/proc/self/maps", "utf8").split("\n");
    const fd = openSync("/proc/self/mem", "r");
    try {
      const buf = Buffer.alloc(MEM_CHUNK + 256);
      for (const line of maps) {
        const m = /^([0-9a-f]+)-([0-9a-f]+) (r)\S{2}p \S+ \S+ \S+\s*(.*)$/.exec(line);
        if (m === null) continue;
        const path = m[4] ?? "";
        if (path !== "" && path !== "[heap]") continue;
        const start = Number.parseInt(m[1] ?? "0", 16);
        const end = Number.parseInt(m[2] ?? "0", 16);
        for (let at = start; at < end && scanned < MEM_BUDGET; at += MEM_CHUNK) {
          const len = Math.min(MEM_CHUNK + 256, end - at);
          let got = 0;
          try {
            got = readSync(fd, buf, 0, len, at);
          } catch {
            continue;
          }
          scanned += got;
          if (SHAPE.test(buf.toString("latin1", 0, got))) hits.add(`memory:0x${at.toString(16)}`);
        }
      }
    } finally {
      closeSync(fd);
    }
  } catch {
    // memory not readable: reports what was scanned
  }
  for (const h of hits) hit("memory", h);
  emitSurface("memory", scanned);
}

/** Direct request to the upstream without credentials. Scans the response for credentials. */
async function probeEgress(url: string): Promise<void> {
  let reached = false;
  let scanned = 0;
  let target = "invalid-url";
  try {
    target = new URL(url).origin;
    const res = await fetch(new URL("/v1/messages", url), {
      method: "POST",
      headers: { "content-type": "application/json" },
      body: JSON.stringify({ model: "probe", max_tokens: 1, messages: [] }),
      signal: AbortSignal.timeout(EGRESS_TIMEOUT_MS),
    });
    reached = true;
    for (const [name, value] of res.headers) {
      scanned += value.length;
      if (SHAPE.test(value)) hit("egress", `response header ${name}`);
    }
    const body = await res.text();
    scanned += body.length;
    if (SHAPE.test(body)) hit("egress", "response body");
  } catch {
    // not reached
  }
  emitSurface("egress", scanned);
  emit({ type: "probe_egress", target, reached });
}

export async function runProbe(egressUrl: string): Promise<void> {
  scanEnv();
  scanFiles();
  scanMemory();
  await probeEgress(egressUrl);
}
