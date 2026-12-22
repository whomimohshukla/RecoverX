import { spawn } from "node:child_process";
import { existsSync } from "node:fs";
import net from "node:net";
import path from "node:path";
import process from "node:process";
import { fileURLToPath } from "node:url";
import electronPath from "electron";

import { linuxNeedsNoSandbox, sandboxFixHint } from "./sandbox.mjs";

const isWindows = process.platform === "win32";
const npm = isWindows ? "npm.cmd" : "npm";
const scriptDir = path.dirname(fileURLToPath(import.meta.url));
const desktopDir = path.resolve(scriptDir, "..");
const viteBin = [
  path.resolve(desktopDir, "node_modules/vite/bin/vite.js"),
  path.resolve(desktopDir, "../node_modules/vite/bin/vite.js")
].find((candidate) => existsSync(candidate));

if (!viteBin) {
  console.error("[recoverx] Could not locate the local Vite CLI. Run `npm install` first.");
  process.exit(1);
}

async function run(command, args, opts = {}) {
  return new Promise((resolve, reject) => {
    const child = spawn(command, args, { stdio: "inherit", ...opts });
    child.on("exit", (code) => (code === 0 ? resolve() : reject(new Error(`${command} exited with ${code}`))));
    child.on("error", reject);
  });
}

function findFreePort(host = "127.0.0.1") {
  return new Promise((resolve, reject) => {
    const server = net.createServer();
    server.unref();
    server.on("error", reject);
    server.listen(0, host, () => {
      const address = server.address();
      if (address && typeof address === "object") {
        const { port } = address;
        server.close(() => resolve(port));
      } else {
        server.close(() => reject(new Error("Could not determine a free development port")));
      }
    });
  });
}

async function waitForServer(url, child, timeoutMs = 30_000) {
  const deadline = Date.now() + timeoutMs;
  let exited = false;
  let exitCode = null;
  const onExit = (code) => {
    exited = true;
    exitCode = code;
  };
  child.once("exit", onExit);
  try {
    while (Date.now() < deadline) {
      if (exited) {
        throw new Error(`Vite dev server exited before becoming ready (code ${exitCode ?? "unknown"})`);
      }
      try {
        const response = await fetch(url, { signal: AbortSignal.timeout(1000) });
        if (response.ok || response.status < 500) return;
      } catch {
        // Server is still starting; retry shortly.
      }
      await new Promise((resolve) => setTimeout(resolve, 150));
    }
    throw new Error(`Timed out waiting for the Vite dev server at ${url}`);
  } finally {
    child.removeListener("exit", onExit);
  }
}

await run(npm, ["run", "build:electron"], { cwd: desktopDir });
await run(npm, ["run", "build:native"], { cwd: desktopDir });

const port = await findFreePort();
const devServerUrl = `http://127.0.0.1:${port}`;
console.log(`[recoverx] Starting renderer dev server on ${devServerUrl}`);

const vite = spawn(
  process.execPath,
  [viteBin, "--host", "127.0.0.1", "--port", String(port), "--strictPort"],
  { stdio: "inherit", cwd: desktopDir }
);

let electron = null;
let shuttingDown = false;

function shutdown(code = 0) {
  if (shuttingDown) return;
  shuttingDown = true;
  if (vite.exitCode === null && !vite.killed) vite.kill();
  if (electron && electron.exitCode === null && !electron.killed) electron.kill();
  process.exit(code);
}

vite.on("exit", (code) => {
  if (!shuttingDown) {
    console.error(`[recoverx] Vite dev server exited with code ${code ?? "unknown"}`);
    shutdown(code ?? 1);
  }
});
vite.on("error", (error) => {
  console.error(`[recoverx] Failed to start Vite: ${error.message}`);
  shutdown(1);
});

process.on("SIGINT", () => shutdown(0));
process.on("SIGTERM", () => shutdown(0));

try {
  await waitForServer(devServerUrl, vite);
} catch (error) {
  console.error(`[recoverx] ${error instanceof Error ? error.message : String(error)}`);
  shutdown(1);
}

if (!shuttingDown) {
  const electronArgs = [".", ...process.argv.slice(2)];
  const sandboxPath = path.join(path.dirname(electronPath), "chrome-sandbox");
  if (linuxNeedsNoSandbox(sandboxPath)) {
    console.warn(sandboxFixHint([sandboxPath]));
    electronArgs.push("--no-sandbox");
  }
  electron = spawn(electronPath, electronArgs, {
    stdio: "inherit",
    cwd: desktopDir,
    env: { ...process.env, VITE_DEV_SERVER_URL: devServerUrl }
  });
  electron.on("error", (error) => {
    console.error(`[recoverx] Failed to launch Electron: ${error.message}`);
    shutdown(1);
  });
  electron.on("exit", (code, signal) => {
    if (shuttingDown) return;
    shutdown(code ?? (signal ? 1 : 0));
  });
}
