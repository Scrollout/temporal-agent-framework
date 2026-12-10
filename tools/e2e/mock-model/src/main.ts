import { loadConfig } from "./config.ts";
import { createMockServer } from "./server.ts";

try {
  const cfg = loadConfig(process.env);
  const server = createMockServer(cfg);
  server.listen(cfg.port, cfg.host, () => {
    console.log(`mock-model listening on ${cfg.host}:${cfg.port} (test-only; records credentials)`);
  });
  const stop = () => server.close(() => process.exit(0));
  process.on("SIGTERM", stop);
  process.on("SIGINT", stop);
} catch (e) {
  console.error(e instanceof Error ? e.message : String(e));
  process.exit(1);
}
