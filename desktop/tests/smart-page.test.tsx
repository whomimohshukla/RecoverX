// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { cleanup, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, beforeEach, describe, expect, it, vi } from "vitest";

import type { Device, EngineStatus, SmartReport } from "../shared/contracts";
import { SmartPage } from "../src/pages/SmartPage";

const disks: Device[] = [
  {
    id: "test:disk:nvme",
    name: "nvme0n1",
    path: "/dev/nvme0n1",
    kind: "disk",
    bus: "nvme",
    vendor: null,
    model: "Fixture NVMe",
    serial: "SN-FIXTURE",
    sizeBytes: 64 * 1024 * 1024,
    logicalSectorSize: 512,
    physicalSectorSize: 512,
    removable: false,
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

const api = vi.hoisted(() => ({
  getAppInfo: vi.fn(),
  getEngineStatus: vi.fn(),
  restartEngine: vi.fn(),
  listDevices: vi.fn(),
  getDevice: vi.fn(),
  scanPartitions: vi.fn(),
  detectFilesystem: vi.fn(),
  startScan: vi.fn(),
  cancelOperation: vi.fn(),
  previewFile: vi.fn(),
  exportFiles: vi.fn(),
  startImaging: vi.fn(),
  querySmart: vi.fn(),
  pickDirectory: vi.fn(),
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
  api.listDevices.mockResolvedValue({ devices: disks, platform: "linux" });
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
});

function renderPage() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <SmartPage />
    </QueryClientProvider>
  );
}

describe("SmartPage", () => {
  it("reports unknown SMART health honestly with the engine note", async () => {
    const report: SmartReport = {
      deviceId: "test:disk:nvme",
      health: "unknown",
      temperatureCelsius: null,
      powerOnHours: null,
      attributes: [],
      note: "Smartctl open device: /dev/nvme0n1 failed: Permission denied"
    };
    api.querySmart.mockResolvedValueOnce(report);

    renderPage();
    await waitFor(() => expect(screen.getByRole("button", { name: /query smart health/i })).toBeEnabled());
    fireEvent.click(screen.getByRole("button", { name: /query smart health/i }));

    await waitFor(() => expect(api.querySmart).toHaveBeenCalledWith("test:disk:nvme"));
    expect(await screen.findByText("Unknown")).toBeInTheDocument();
    expect(screen.getByText(/Permission denied/)).toBeInTheDocument();
    expect(screen.getAllByText("Not reported").length).toBeGreaterThanOrEqual(2);
    expect(screen.getByText(/No SMART attribute table was returned/)).toBeInTheDocument();
  });

  it("displays real attributes and failing state from the report", async () => {
    const report: SmartReport = {
      deviceId: "test:disk:nvme",
      health: "warning",
      temperatureCelsius: 41,
      powerOnHours: 1200,
      attributes: [
        { id: 5, name: "Reallocated_Sector_Ct", rawValue: 0, worst: 100, threshold: 10, failing: false },
        { id: 197, name: "Current_Pending_Sector", rawValue: 8, worst: 99, threshold: 0, failing: true }
      ],
      note: null
    };
    api.querySmart.mockResolvedValueOnce(report);

    renderPage();
    await waitFor(() => expect(screen.getByRole("button", { name: /query smart health/i })).toBeEnabled());
    fireEvent.click(screen.getByRole("button", { name: /query smart health/i }));

    expect(await screen.findByText("Warning")).toBeInTheDocument();
    expect(screen.getByText("41 °C")).toBeInTheDocument();
    expect(screen.getByText("1200 hours")).toBeInTheDocument();
    expect(screen.getByText("Current_Pending_Sector")).toBeInTheDocument();
    expect(screen.getByText("Failing")).toBeInTheDocument();
  });
});
