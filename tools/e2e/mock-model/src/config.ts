// Configuration from the environment. No default for the listen host or port (constitution VIII).
export interface Config {
  host: string;
  port: number;
  text: string;
  chunks: number;
  chunkDelayMs: number;
}

const DEFAULT_TEXT =
  "This is a fixed answer from the mock model. It arrives in several parts so that tests can see streaming.";

function required(env: NodeJS.ProcessEnv, name: string): string {
  const v = env[name];
  if (v === undefined || v === "") throw new Error(`${name} is required`);
  return v;
}

function int(env: NodeJS.ProcessEnv, name: string, fallback: number, min: number): number {
  const raw = env[name];
  if (raw === undefined || raw === "") return fallback;
  const n = Number(raw);
  if (!Number.isInteger(n) || n < min) throw new Error(`${name} must be an integer >= ${min}`);
  return n;
}

export function loadConfig(env: NodeJS.ProcessEnv): Config {
  if (env["MOCK_MODEL_ALLOW"] !== "1") {
    throw new Error(
      "refusing to start: this server records credentials and is test-only; set MOCK_MODEL_ALLOW=1 to confirm",
    );
  }
  return {
    host: required(env, "MOCK_MODEL_LISTEN_HOST"),
    port: int({ P: required(env, "MOCK_MODEL_LISTEN_PORT") }, "P", 0, 0),
    text: env["MOCK_MODEL_TEXT"] || DEFAULT_TEXT,
    chunks: int(env, "MOCK_MODEL_CHUNKS", 5, 1),
    chunkDelayMs: int(env, "MOCK_MODEL_CHUNK_DELAY_MS", 20, 0),
  };
}
