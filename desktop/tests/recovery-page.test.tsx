// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { act, cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { Device, EngineStatus, RecoverableFile, RecoveryReport, ScanResult } from "../shared/contracts";
import { RecoveryPage } from "../src/pages/RecoveryPage";
import { ingestEngineEvent, resetOperationStore } from "../src/stores/operation-store";
import { LightweightTooltipProvider } from "./helpers";

const devices: Device[] = [
  {
    id: "test:disk:fixture",
    name: "fixture.img",
    path: "/tmp/fixture.img",
    kind: "disk",
    bus: "test",
    vendor: null,
    model: "Disposable fixture",
    serial: null,
    sizeBytes: 4096,
    logicalSectorSize: 512,
    physicalSectorSize: 512,
    removable: true,
    readOnly: false,
    systemDisk: false,
    filesystem: null,
    mountPoints: [],
    access: {
      readable: true,
      requiresElevation: false,
      code: "readable",
      message: "Readable"
    },
    partitions: []
  }
];

const engineStatus: EngineStatus = {
  state: "ready",
  info: {
    name: "RecoverX Native Engine",
    version: "0.1.0",
    protocolVersion: 1,
    platform: "linux",
    arch: "x86_64",
    elevated: false,
    capabilities: {
      deviceDiscovery: true,
      readOnlyBlockAccess: true,
      filesystemMetadata: true,
      quickScan: true,
      deepScan: true,
      signatureScan: true,
      recoveryExport: true,
      diskImaging: true,
      smartMonitor: true
    }
  },
  error: null,
  enginePath: "/tmp/recoverx-engine"
};

const recoverableFile: RecoverableFile = {
  id: "file-1",
  name: "photo.png",
  originalPath: "/photo.png",
  sizeBytes: 8,
  kind: "image",
  recoverability: "excellent",
  sourceOffset: 1024,
  deleted: true,
  previewAvailable: true
};

const scanResult: ScanResult = {
  scanId: "scan-op-1",
  deviceId: "test:disk:fixture",
  files: [recoverableFile],
  cancelled: false,
  bytesScanned: 4096,
  elapsedMs: 200
};

const api = vi.hoisted(() => ({
  getAppInfo: vi.fn(),
  getEngineStatus: vi.fn(),
  restartEngine: vi.fn(),
  listDevices: vi.fn(),
  getDevice: vi.fn(),
  openImage: vi.fn(),
  scanPartitions: vi.fn(),
  detectFilesystem: vi.fn(),
  startScan: vi.fn(),
  cancelOperation: vi.fn(),
  previewFile: vi.fn(),
  exportFiles: vi.fn(),
  startImaging: vi.fn(),
  querySmart: vi.fn(),
  pickDirectory: vi.fn(),
  pickFile: vi.fn(),
  saveFile: vi.fn(),
  onEngineEvent: vi.fn(() => () => undefined)
}));

vi.mock("../src/lib/recoverx", async (importOriginal) => {
  const actual = await importOriginal<typeof import("../src/lib/recoverx")>();
  return { ...actual, recoverxApi: api };
});

afterEach(() => {
  cleanup();
});

beforeEach(() => {
  Object.values(api).forEach((value) => {
    if (typeof value === "function" && "mockClear" in value) value.mockClear();
  });
  api.listDevices.mockResolvedValue({ devices, platform: "linux" });
  api.getEngineStatus.mockResolvedValue(engineStatus);
  api.getAppInfo.mockResolvedValue({
    name: "RecoverX",
    version: "0.1.0",
    platform: "linux",
    arch: "x64",
    isPackaged: false,
    electronVersion: "45.0.0",
    engineStatus
  });
  api.startScan.mockResolvedValue({ operationId: "scan-op-1" });
  api.previewFile.mockResolvedValue({
    scanId: "scan-op-1",
    fileId: "file-1",
    name: "photo.png",
    kind: "image",
    sizeBytes: 8,
    mimeType: "image/png",
    encoding: "base64",
    dataBase64: Buffer.from("PNGDATA0", "utf8").toString("base64"),
    bytesReturned: 8,
    truncated: false
  });
  api.exportFiles.mockResolvedValue({ operationId: "export-op-1" });
  api.pickDirectory.mockResolvedValue({ path: null });
  api.detectFilesystem.mockResolvedValue({ filesystem: null });
  api.scanPartitions.mockResolvedValue({ scheme: "unknown", entries: [] });
});

function renderPage() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <LightweightTooltipProvider>
        <RecoveryPage />
      </LightweightTooltipProvider>
    </QueryClientProvider>
  );
}

describe("RecoveryPage", () => {
  it("runs a scan, previews real bytes, and reports a verified export", async () => {
    resetOperationStore();

    renderPage();
    await waitFor(() => expect(api.listDevices).toHaveBeenCalled());
    await waitFor(() =>
      expect((screen.getByLabelText("Source device") as HTMLSelectElement).value).toBe("test:disk:fixture")
    );
    await waitFor(() => expect(screen.getByRole("button", { name: /start scan/i })).toBeEnabled());

    fireEvent.click(screen.getByRole("button", { name: /start scan/i }));
    await waitFor(() =>
      expect(api.startScan).toHaveBeenCalledWith({
        deviceId: "test:disk:fixture",
        partitionId: null,
        mode: "quick",
        includeDirectories: false
      })
    );

    act(() => {
      ingestEngineEvent({
        type: "operation.progress",
        requestId: "scan-op-1",
        payload: {
          stage: "enumerating_entries",
          bytesProcessed: 1024,
          totalBytes: 4096,
          filesFound: 1,
          elapsedMs: 100
        }
      });
    });
    expect(await screen.findByText(/Enumerating files and deleted entries/)).toBeInTheDocument();

    act(() => {
      ingestEngineEvent({ type: "scan.completed", requestId: "scan-op-1", payload: scanResult });
    });
    expect((await screen.findAllByText("photo.png")).length).toBeGreaterThan(0);
    expect(screen.getByText(/Scan completed/)).toBeInTheDocument();

    fireEvent.click(screen.getByRole("button", { name: "Preview photo.png" }));
    await waitFor(() =>
      expect(api.previewFile).toHaveBeenCalledWith({
        scanId: "scan-op-1",
        fileId: "file-1",
        maxBytes: 512 * 1024
      })
    );
    const image = await screen.findByAltText("Preview of photo.png");
    expect(image.getAttribute("src")).toMatch(/^data:image\/png;base64,/);

    fireEvent.click(screen.getByRole("button", { name: "Close" }));

    fireEvent.click(screen.getByLabelText("Select photo.png"));
    fireEvent.change(screen.getByLabelText("Recovery destination folder"), {
      target: { value: "/tmp/out" }
    });
    fireEvent.click(screen.getByRole("button", { name: "Export 1 selected file" }));
    await waitFor(() =>
      expect(api.exportFiles).toHaveBeenCalledWith({
        scanId: "scan-op-1",
        fileIds: ["file-1"],
        destination: "/tmp/out",
        preserveDirectoryStructure: true,
        overwriteExisting: false
      })
    );

    const exportReport: RecoveryReport = {
      destination: "/tmp/out",
      requested: 1,
      recovered: 1,
      failed: 0,
      items: [
        {
          fileId: "file-1",
          destination: "/tmp/out/photo.png",
          bytesWritten: 8,
          verifiedSha256: "b".repeat(64),
          success: true,
          error: null
        }
      ]
    };
    act(() => {
      ingestEngineEvent({
        type: "recovery.completed",
        requestId: "export-op-1",
        payload: exportReport
      });
    });
    expect(await screen.findByText(/Export report/)).toBeInTheDocument();
    expect(screen.getByText("Verified")).toBeInTheDocument();
  });

  it("opens a raw disk image and selects it as the scan source", async () => {
    resetOperationStore();
    const imageDevice: Device = {
      ...devices[0],
      id: "image:disk:abc123",
      name: "deleted-demo.img",
      path: "/tmp/deleted-demo.img",
      bus: "image",
      model: "Disk image file",
      readOnly: true
    };
    api.pickFile.mockResolvedValueOnce({ path: "/tmp/deleted-demo.img" });
    api.openImage.mockResolvedValueOnce(imageDevice);

    renderPage();
    await waitFor(() =>
      expect((screen.getByLabelText("Source device") as HTMLSelectElement).value).toBe("test:disk:fixture")
    );

    fireEvent.click(screen.getByRole("button", { name: /open disk image/i }));
    await waitFor(() => expect(api.openImage).toHaveBeenCalledWith({ path: "/tmp/deleted-demo.img" }));
    await waitFor(() => {
      const select = screen.getByLabelText("Source device") as HTMLSelectElement;
      expect(select.value).toBe("image:disk:abc123");
      expect([...select.options].map((option) => option.value)).toContain("image:disk:abc123");
    });
    expect(screen.getByText("Disk image")).toBeInTheDocument();
  });

  it("surfaces a structured destination rejection from the engine", async () => {
    const { RecoverxApiError } = await import("../src/lib/recoverx");
    resetOperationStore();
    api.exportFiles.mockRejectedValueOnce(
      new RecoverxApiError({
        code: "DESTINATION_REJECTED",
        message: "Destination is inside the source mount point",
        recoverable: false
      })
    );

    renderPage();
    await waitFor(() =>
      expect((screen.getByLabelText("Source device") as HTMLSelectElement).value).toBe("test:disk:fixture")
    );
    await waitFor(() => expect(screen.getByRole("button", { name: /start scan/i })).toBeEnabled());
    fireEvent.click(screen.getByRole("button", { name: /start scan/i }));
    await waitFor(() => expect(api.startScan).toHaveBeenCalled());

    act(() => {
      ingestEngineEvent({ type: "scan.completed", requestId: "scan-op-1", payload: scanResult });
    });
    await screen.findAllByText("photo.png");
    fireEvent.click(screen.getByLabelText("Select photo.png"));
    fireEvent.change(screen.getByLabelText("Recovery destination folder"), {
      target: { value: "/tmp/out" }
    });
    fireEvent.click(screen.getByRole("button", { name: "Export 1 selected file" }));
    expect(await screen.findByText("Destination rejected by the safety check")).toBeInTheDocument();
    expect(screen.getByText(/Destination is inside the source mount point/)).toBeInTheDocument();
  });
});
