import { readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { describe, expect, it } from "vitest";

import { IPC_CHANNELS } from "../shared/ipc";

const desktopDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");

describe("sandboxed preload channel whitelist", () => {
  it("stays in sync with the shared IPC channel constants", () => {
    const source = readFileSync(path.join(desktopDir, "electron", "preload.ts"), "utf8");
    const block = source.match(/const CHANNELS = \{([\s\S]*?)\} as const;/);
    expect(block).not.toBeNull();
    const mirror: Record<string, string> = {};
    for (const match of block![1].matchAll(/(\w+):\s*"([^"]+)"/g)) {
      mirror[match[1]] = match[2];
    }
    expect(mirror).toEqual(IPC_CHANNELS);
  });

  it("keeps the sandboxed preload free of local runtime imports", () => {
    const source = readFileSync(path.join(desktopDir, "electron", "preload.ts"), "utf8");
    const imports = [...source.matchAll(/^import\s+(?!type\b).*$/gm)].map((match) => match[0]);
    expect(imports).toEqual(['import { contextBridge, ipcRenderer } from "electron";']);
  });
});
