// @vitest-environment jsdom
import "@testing-library/jest-dom/vitest";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { render, screen, waitFor } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";

import type { Device, EngineStatus } from "../shared/contracts";
import { TooltipProvider } from "../src/components/ui/tooltip";
import { DashboardPage } from "../src/pages/DashboardPage";

const devices: Device[] = [
  {
    id: "linux:block:8:0",
    name: "sda",
    path: "/dev/block/8:0",
    kind: "disk",
    bus: "sata",
    vendor: "ATA",
    model: "RecoverX Test SSD",
    serial: "RX-123456",
    sizeBytes: 512_110_190_592,
    logicalSectorSize: 512,
    physicalSectorSize: 4096,
    removable: false,
    readOnly: false,
    systemDisk: true,
    filesystem: null,
    mountPoints: [],
    access: {
      readable: false,
      requiresElevation: true,
      code: "permission_denied",
      message: "Elevated privileges are required to open /dev/block/8:0 read-only"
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
          readable: false,
          requiresElevation: true,
          code: "permission_denied",
          message: "Elevated privileges are required to open /dev/block/8:1 read-only"
        }
      }
    ]
  }
];

const engineStatus: EngineStatus = {
  state: "ready",
  info: {
    name: "recoverx-engine",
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

vi.mock("../src/lib/recoverx", () => ({
  recoverxApi: {
    getAppInfo: vi.fn(async () => ({
      name: "RecoverX",
      version: "0.1.0",
      platform: "linux",
      arch: "x64",
      isPackaged: false,
      electronVersion: "45.0.0",
      engineStatus
    })),
    getEngineStatus: vi.fn(async () => engineStatus),
    restartEngine: vi.fn(async () => engineStatus),
    listDevices: vi.fn(async () => ({ devices, platform: "linux" as const })),
    getDevice: vi.fn(async () => devices[0]),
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
  }
}));

function renderPage() {
  const queryClient = new QueryClient({ defaultOptions: { queries: { retry: false } } });
  return render(
    <QueryClientProvider client={queryClient}>
      <TooltipProvider>
        <DashboardPage />
      </TooltipProvider>
    </QueryClientProvider>
  );
}

beforeEach(() => {
  window.HTMLElement.prototype.scrollIntoView = vi.fn();
});

describe("DashboardPage", () => {
  it("renders real device data from the bridge and honest capability states", async () => {
    renderPage();
    expect(await screen.findByText("RecoverX Test SSD")).toBeInTheDocument();
    expect(screen.getAllByText("/dev/block/8:0").length).toBeGreaterThan(0);
    expect(screen.getByText("sda1")).toBeInTheDocument();
    expect(screen.getByText(/EFI/)).toBeInTheDocument();
    expect(screen.getByText("Standard permissions detected")).toBeInTheDocument();
    expect(screen.getByText(/SSD & overwrite warning/)).toBeInTheDocument();
    expect(screen.getByText("System disk")).toBeInTheDocument();
    await waitFor(() => expect(screen.getByText("Recovery pipeline")).toBeInTheDocument());
    expect(screen.getByText(/Nothing below is simulated/)).toBeInTheDocument();
  });
});
