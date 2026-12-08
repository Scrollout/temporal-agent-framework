// Generate the TypeScript client from the control-api contract (R7a).
// Output: src/api/gen/ (committed). Temp files: .tsp-out/ (gitignored).
import { execFileSync } from "node:child_process";
import { cpSync, mkdirSync, rmSync, copyFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const root = join(dirname(fileURLToPath(import.meta.url)), "..");
const contract = join(root, "../../services/control-api/api/v1/main.tsp");
const tmp = join(root, ".tsp-out");
const out = join(root, "src/api/gen");
const bin = (name: string) => join(root, "node_modules/.bin", name);

rmSync(tmp, { recursive: true, force: true });
mkdirSync(join(tmp, "contract"), { recursive: true });
// Copy the contract here so its imports resolve from apps/ui/node_modules.
copyFileSync(contract, join(tmp, "contract/main.tsp"));
execFileSync(
  bin("tsp"),
  ["compile", join(tmp, "contract/main.tsp"), "--config", join(root, "tspconfig.yaml")],
  { cwd: root, stdio: "inherit" },
);

rmSync(out, { recursive: true, force: true });
// The emitted package.json and tsconfig.json are templates; only src/ is kept.
cpSync(join(tmp, "client/src"), out, { recursive: true });
execFileSync(bin("prettier"), ["--write", "src/api/gen"], { cwd: root, stdio: "inherit" });
rmSync(tmp, { recursive: true, force: true });
