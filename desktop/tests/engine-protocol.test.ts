import { spawn, spawnSync } from "node:child_process";
import { existsSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

import { EngineMessageSchema, EngineInfoSchema, DeviceListResponseSchema } from "../shared/contracts";

const desktopDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const rootDir = path.resolve(desktopDir, "..");
const exe = process.platform === "win32" ? "recoverx-engine.exe" : "recoverx-engine";
const candidates = [
  process.env.RECOVERX_ENGINE_PATH,
  path.join(desktopDir, "resources", "bin", exe),
  path.join(rootDir, "native", "target", "release", exe),
  path.join(rootDir, "native", "target", "debug", exe)
].filter((candidate): candidate is string => Boolean(candidate));
const enginePath = candidates.find((candidate) => existsSync(candidate));

if (!enginePath) {
  const check = spawnSync("cargo", ["--version"], { encoding: "utf8" });
  if (check.status !== 0) {
    console.warn("Skipping native engine integration test: no built engine binary and no cargo on PATH.");
  }
}

describe.skipIf(!enginePath)("native engine NDJSON protocol", () => {
  it("responds to engine.info and devices.list with valid contracts", async () => {
    const child = spawn(enginePath as string, ["serve"], { stdio: ["pipe", "pipe", "pipe"] });
    const responses = new Map<string, unknown>();
    let buffer = "";
    child.stdout.setEncoding("utf8");
    child.stdout.on("data", (chunk: string) => {
      buffer += chunk;
      let newline = buffer.indexOf("\n");
      while (newline !== -1) {
        const line = buffer.slice(0, newline).trim();
        buffer = buffer.slice(newline + 1);
        if (line) {
          const parsed = EngineMessageSchema.parse(JSON.parse(line));
          if ("id" in parsed) responses.set(parsed.id, parsed);
        }
        newline = buffer.indexOf("\n");
      }
    });

    const waitFor = (id: string) =>
      new Promise<Record<string, unknown>>((resolve, reject) => {
        const started = Date.now();
        const timer = setInterval(() => {
          const found = responses.get(id);
          if (found) {
            clearInterval(timer);
            resolve(found as Record<string, unknown>);
          } else if (Date.now() - started > 10_000) {
            clearInterval(timer);
            reject(new Error(`Timed out waiting for response ${id}`));
          }
        }, 20);
      });

    try {
      child.stdin.write(`${JSON.stringify({ id: "info-1", method: "engine.info", params: {} })}\n`);
     child.stdin.write(`${JSON.stringify({ id: "devices-1", method: "devices.list", params: {} })}\n`);

      const infoResponse = await waitFor("info-1");
      expect(infoResponse.error).toBeUndefined();
      const info = EngineInfoSchema.parse(infoResponse.result);
      expect(info.capabilities.deviceDiscovery).toBe(true);
      expect(info.capabilities.quickScan).toBe(true);

      const devicesResponse = await waitFor("devices-1");
      expect(devicesResponse.error).toBeUndefined();
      const devices = DeviceListResponseSchema.parse(devicesResponse.result);
      expect(devices.platform).toBe(info.platform);

      child.stdin.write(`${JSON.stringify({ id: "bad-1", method: "nope", params: {} })}\n`);
      const badResponse = await waitFor("bad-1");
      expect(badResponse.result).toBeUndefined();
      expect((badResponse.error as { code: string }).code).toBe("METHOD_NOT_FOUND");
    } finally {
      child.stdin.end();
      child.kill();
    }
  }, 15_000);
});
