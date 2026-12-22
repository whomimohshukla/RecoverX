import { describe, expect, it } from "vitest";

import {
  AppInfoSchema,
  DeviceIdInputSchema,
  DeviceListResponseSchema,
  EngineMessageSchema,
  ImageReportSchema,
  PROTOCOL_VERSION,
  RecoverableFileSchema,
  RecoveryPreviewSchema,
  RecoveryReportSchema,
  ScanProgressSchema,
  ScanResultSchema,
  SmartReportSchema
} from "../shared/contracts";

const validDevice = {
  id: "linux:block:8:0",
  name: "sda",
  path: "/dev/block/8:0",
  kind: "disk",
  bus: "sata",
  vendor: "ATA",
  model: "Example SSD",
  serial: "SN-001",
  sizeBytes: 512_110_190_592,
  logicalSectorSize: 512,
  physicalSectorSize: 4096,
  removable: false,
  readOnly: false,
  systemDisk: true,
  filesystem: null,
  mountPoints: [],
  access: {
    readable: true,
    requiresElevation: false,
    code: "readable",
    message: "Device can be opened read-only"
  },
  partitions: [
    {
      id: "linux:partition:8:1",
      name: "sda1",
      path: "/dev/block/8:1",
      number: 1,
      offsetBytes: 1_048_576,
      sizeBytes: 536_870_912,
      removable: false,
      readOnly: false,
      filesystem: {
        type: "vfat",
        label: "EFI",
        uuid: "ABCD-1234",
        mountPoints: ["/boot/efi"]
      },
      mountPoints: ["/boot/efi"],
      access: {
        readable: true,
        requiresElevation: false,
        code: "readable",
        message: "Device can be opened read-only"
      }
    }
  ]
};

describe("shared contracts", () => {
  it("accepts a complete device list response", () => {
    const parsed = DeviceListResponseSchema.parse({ devices: [validDevice], platform: "linux" });
    expect(parsed.devices).toHaveLength(1);
    expect(parsed.devices[0].partitions[0].filesystem?.label).toBe("EFI");
  });

  it("rejects malformed device payloads", () => {
    expect(() =>
      DeviceListResponseSchema.parse({
        devices: [{ ...validDevice, sizeBytes: -1 }],
        platform: "linux"
      })
    ).toThrow();
  });

  it("restricts device IDs to safe characters", () => {
    expect(DeviceIdInputSchema.safeParse({ id: "windows:disk:0" }).success).toBe(true);
    expect(DeviceIdInputSchema.safeParse({ id: "windows:volume:abcd-1234" }).success).toBe(true);
    expect(DeviceIdInputSchema.safeParse({ id: "../../etc/passwd" }).success).toBe(false);
    expect(DeviceIdInputSchema.safeParse({ id: "disk with spaces" }).success).toBe(false);
    expect(DeviceIdInputSchema.safeParse({ id: "" }).success).toBe(false);
  });

  it("validates engine protocol messages", () => {
    expect(EngineMessageSchema.safeParse({ id: "1", result: { ok: true } }).success).toBe(true);
    expect(
      EngineMessageSchema.safeParse({
        id: "2",
        error: { code: "DEVICE_NOT_FOUND", message: "missing", recoverable: false }
      }).success
    ).toBe(true);
    expect(
      EngineMessageSchema.safeParse({ event: { type: "scan.progress", requestId: "3", payload: { percent: 5 } } })
        .success
    ).toBe(true);
    expect(EngineMessageSchema.safeParse({ unexpected: true }).success).toBe(false);
  });

  it("validates scan progress, files, previews, export reports, imaging and SMART reports", () => {
    expect(
      ScanProgressSchema.parse({
        stage: "carving_signatures",
        bytesProcessed: 1024,
        totalBytes: 4096,
        filesFound: 2,
        elapsedMs: 50
      }).stage
    ).toBe("carving_signatures");
    expect(
      ScanProgressSchema.safeParse({
        stage: "not-a-stage",
        bytesProcessed: 0,
        totalBytes: 0,
        filesFound: 0,
        elapsedMs: 0
      }).success
    ).toBe(false);

    const file = RecoverableFileSchema.parse({
      id: "file-1",
      name: "photo.png",
      originalPath: "/photo.png",
      sizeBytes: 4096,
      kind: "image",
      recoverability: "excellent",
      sourceOffset: 4096,
      deleted: true,
      previewAvailable: true
    });
    expect(RecoverableFileSchema.safeParse({ ...file, sizeBytes: -1 }).success).toBe(false);

    const scan = ScanResultSchema.parse({
      scanId: "scan-1",
      deviceId: "linux:block:8:0",
      files: [file],
      cancelled: false,
      bytesScanned: 4096,
      elapsedMs: 120
    });
    expect(scan.files).toHaveLength(1);

    expect(
      RecoveryPreviewSchema.parse({
        scanId: "scan-1",
        fileId: "file-1",
        name: "photo.png",
        kind: "image",
        sizeBytes: 4096,
        mimeType: "image/png",
        encoding: "base64",
        dataBase64: "UE5H",
        bytesReturned: 3,
        truncated: true
      }).encoding
    ).toBe("base64");

    const report = RecoveryReportSchema.parse({
      destination: "/tmp/out",
      requested: 1,
      recovered: 1,
      failed: 0,
      items: [
        {
          fileId: "file-1",
          destination: "/tmp/out/photo.png",
          bytesWritten: 4096,
          verifiedSha256: "a".repeat(64),
          success: true,
          error: null
        }
      ]
    });
    expect(report.recovered).toBe(1);

    expect(
      ImageReportSchema.parse({
        destination: "/tmp/out/disk.img",
        bytesWritten: 4096,
        badSectors: 0,
        mapFile: null,
        verified: true,
        cancelled: false
      }).verified
    ).toBe(true);

    const smart = SmartReportSchema.parse({
      deviceId: "linux:disk:test",
      health: "unknown",
      temperatureCelsius: null,
      powerOnHours: null,
      attributes: [],
      note: "smartctl permission denied"
    });
    expect(smart.health).toBe("unknown");
    expect(SmartReportSchema.safeParse({ ...smart, health: "great" }).success).toBe(false);
  });

  it("validates app info with engine status", () => {
    const parsed = AppInfoSchema.parse({
      name: "RecoverX",
      version: "0.1.0",
      platform: "linux",
      arch: "x64",
      isPackaged: false,
      electronVersion: "45.0.0",
      engineStatus: {
        state: "ready",
        info: {
          name: "recoverx-engine",
          version: "0.1.0",
          protocolVersion: PROTOCOL_VERSION,
          platform: "linux",
          arch: "x86_64",
          elevated: false,
          capabilities: {
            deviceDiscovery: true,
            readOnlyBlockAccess: true,
            filesystemMetadata: true,
            quickScan: false,
            deepScan: false,
            signatureScan: false,
            recoveryExport: false,
            diskImaging: false,
            smartMonitor: false
          }
        },
        error: null,
        enginePath: "/opt/recoverx/bin/recoverx-engine"
      }
    });
    expect(parsed.engineStatus.state).toBe("ready");
  });
});
