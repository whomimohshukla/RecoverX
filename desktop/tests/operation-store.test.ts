import { beforeEach, describe, expect, it } from "vitest";

import type { EngineEvent } from "../shared/contracts";
import {
  ensureOperation,
  getOperation,
  ingestEngineEvent,
  resetOperationStore
} from "../src/stores/operation-store";

const progressPayload = {
  stage: "enumerating_entries",
  bytesProcessed: 1024,
  totalBytes: 4096,
  filesFound: 2,
  elapsedMs: 50
};

const scanResultPayload = {
  scanId: "scan-1",
  deviceId: "test:disk:fixture",
  files: [
    {
      id: "file-1",
      name: "photo.png",
      originalPath: "/photo.png",
      sizeBytes: 4,
      kind: "image",
      recoverability: "excellent",
      sourceOffset: 1024,
      deleted: true,
      previewAvailable: true
    }
  ],
  cancelled: false,
  bytesScanned: 4096,
  elapsedMs: 200
};

const exportReportPayload = {
  destination: "/tmp/out",
  requested: 1,
  recovered: 1,
  failed: 0,
  items: [
    {
      fileId: "file-1",
      destination: "/tmp/out/photo.png",
      bytesWritten: 4,
      verifiedSha256: "a".repeat(64),
      success: true,
      error: null
    }
  ]
};

const imagingReportPayload = {
  destination: "/tmp/out/disk.img",
  bytesWritten: 4096,
  badSectors: 0,
  mapFile: null,
  verified: true,
  cancelled: false
};

function event(type: string, payload: unknown, requestId: string | null = "op-1"): EngineEvent {
  return { type, requestId, payload };
}

beforeEach(() => {
  resetOperationStore();
});

describe("operation event store", () => {
  it("buffers progress that arrives before the operation id is known", () => {
    expect(ingestEngineEvent(event("operation.progress", progressPayload, "scan-early"))).toBe(true);
    expect(getOperation("scan-early")?.progress).toEqual(progressPayload);

    ensureOperation("scan-early");
    const state = getOperation("scan-early");
    expect(state?.progress).toEqual(progressPayload);
    expect(state?.terminal).toBeNull();
  });

  it("stores validated terminal results for scan, export and imaging", () => {
    expect(ingestEngineEvent(event("scan.completed", scanResultPayload, "scan-1"))).toBe(true);
    const scan = getOperation("scan-1");
    expect(scan?.terminal?.kind).toBe("scan");
    if (scan?.terminal?.kind === "scan") {
      expect(scan.terminal.result.files[0].name).toBe("photo.png");
    }

    // A late progress event after the terminal event must not regress state.
    expect(ingestEngineEvent(event("operation.progress", progressPayload, "scan-1"))).toBe(true);
    expect(getOperation("scan-1")?.progress).toBeNull();

    expect(ingestEngineEvent(event("recovery.completed", exportReportPayload, "export-1"))).toBe(true);
    const exportState = getOperation("export-1");
    expect(exportState?.terminal?.kind).toBe("export");
    if (exportState?.terminal?.kind === "export") {
      expect(exportState.terminal.result.recovered).toBe(1);
    }

    expect(ingestEngineEvent(event("imaging.completed", imagingReportPayload, "image-1"))).toBe(true);
    const imagingState = getOperation("image-1");
    expect(imagingState?.terminal?.kind).toBe("imaging");
    if (imagingState?.terminal?.kind === "imaging") {
      expect(imagingState.terminal.result.verified).toBe(true);
    }
  });

  it("maps operation.failed to a structured error terminal state", () => {
    expect(
      ingestEngineEvent(
        event("operation.failed", {
          code: "DESTINATION_REJECTED",
          message: "Destination is on the source mount",
          recoverable: false
        })
      )
    ).toBe(true);
    const state = getOperation("op-1");
    expect(state?.terminal?.kind).toBe("error");
    if (state?.terminal?.kind === "error") {
      expect(state.terminal.error.code).toBe("DESTINATION_REJECTED");
    }
  });

  it("drops malformed payloads and events without a request id", () => {
    expect(ingestEngineEvent(event("operation.progress", { stage: "nope" }))).toBe(false);
    expect(ingestEngineEvent(event("scan.completed", { scanId: "scan-1" }))).toBe(false);
    expect(ingestEngineEvent(event("recovery.completed", {}, "x"))).toBe(false);
    expect(ingestEngineEvent(event("imaging.completed", {}, "x"))).toBe(false);
    expect(
      ingestEngineEvent(event("operation.failed", { message: "missing code" }, "x"))
    ).toBe(false);
    expect(ingestEngineEvent(event("unknown.event", {}, "x"))).toBe(false);
    expect(ingestEngineEvent(event("operation.progress", progressPayload, null))).toBe(false);
    expect(getOperation("op-1")).toBeUndefined();
  });
});
