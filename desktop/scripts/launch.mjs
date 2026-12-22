import { spawn } from "node:child_process";
import { existsSync } from "node:fs";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";

import { linuxNeedsNoSandbox, sandboxFixHint } from "./sandbox.mjs";

const scriptDir = path.dirname(fileURLToPath(import.meta.url));
const rootDir = path.resolve(scriptDir, "../..");
const executable =
  process.platform === "win32"
    ? path.join(rootDir, "desktop", "release", "win-unpacked", "recoverx.exe")
    : path.join(rootDir, "desktop", "release", "linux-unpacked", "recoverx");

if (!existsSync(executable)) {
  console.error(`[recoverx] Packaged app not found at ${executable}. Build it first with: npm run package:linux`);
  process.exit(1);
}

const args = [...process.argv.slice(2)];
const sandboxPath = path.join(path.dirname(executable), "chrome-sandbox");
if (linuxNeedsNoSandbox(sandboxPath)) {
  console.warn(sandboxFixHint([sandboxPath, path.resolve(rootDir, "node_modules/electron/dist/chrome-sandbox")]));
  args.unshift("--no-sandbox");
}

const child = spawn(executable, args, { stdio: "inherit" });
child.on("error", (error) => {
  console.error(`[recoverx] Failed to launch packaged app: ${error.message}`);
  process.exit(1);
});
child.on("exit", (code, signal) => {
  process.exit(code ?? (signal ? 1 : 0));
});
for (const signal of ["SIGINT", "SIGTERM"]) {
  process.on(signal, () => {
    if (child.exitCode === null) child.kill(signal);
  });
}
