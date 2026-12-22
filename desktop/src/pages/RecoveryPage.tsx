import { useEffect, useMemo, useState } from "react";
import {
  CheckCircle2,
  Download,
  FolderOpen,
  Loader2,
  Play,
  Search,
  ShieldCheck,
  Square,
  X
} from "lucide-react";

import {
  type CarvingMode,
  type EngineErrorPayload,
  type FileKind,
  type FileSystemInfo,
  type PartitionTable,
  type RecoverableFile,
  type ScanMode,
  type ScanStartInput
} from "@shared/contracts";
import { ErrorNotice } from "@/components/ErrorNotice";
import { FilePreviewDialog } from "@/components/recovery/FilePreviewDialog";
import { FileResultsTable } from "@/components/recovery/FileResultsTable";
import { SourceSelector } from "@/components/SourceSelector";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Progress } from "@/components/ui/progress";
import { Separator } from "@/components/ui/separator";
import { formatBytes, formatCount } from "@/lib/format";
import {
  useCancelOperation,
  useDetectFilesystem,
  useDevices,
  useEngineStatus,
  useExportFiles,
  useOpenImage,
  usePickDirectory,
  usePickFile,
  useScanPartitions,
  useStartScan
} from "@/lib/queries";
import { toEngineErrorPayload } from "@/lib/recoverx";
import { useOperation, ensureOperation } from "@/stores/operation-store";

const STAGE_LABEL: Record<string, string> = {
  initializing: "Initializing read-only reader",
  locating_file_system: "Locating filesystem",
  parsing_file_system: "Parsing filesystem metadata",
  enumerating_entries: "Enumerating files and deleted entries",
  carving_signatures: "Carving file signatures",
  imaging: "Imaging",
  verifying: "Verifying",
  exporting: "Exporting recovered files",
  completed: "Completed",
  cancelled: "Cancelled"
};

const SCAN_MODES: Array<{ id: ScanMode; label: string; description: string }> = [
  {
    id: "quick",
    label: "Quick scan",
    description:
      "Walks live filesystem metadata (FAT/exFAT/NTFS/ext2-4) to enumerate existing and deleted entries with paths and extents."
  },
  {
    id: "deep",
    label: "Deep scan",
    description:
      "Runs the filesystem metadata scan first, then validates file signatures across raw/damaged regions where metadata is missing."
  },
  {
    id: "signature",
    label: "Signature scan",
    description:
      "Carves JPEG, PNG, GIF, PDF, ZIP, SQLite and MP4/MOV files directly from raw bytes, validating structure before reporting them."
  }
];

const KIND_OPTIONS: Array<{ value: "all" | FileKind; label: string }> = [
  { value: "all", label: "All kinds" },
  { value: "document", label: "Documents" },
  { value: "image", label: "Images" },
  { value: "video", label: "Video" },
  { value: "audio", label: "Audio" },
  { value: "archive", label: "Archives" },
  { value: "other", label: "Other" },
  { value: "unknown", label: "Unknown" }
];

const SELECT_CLASS =
  "h-9 w-full rounded-lg border border-input bg-black/25 px-3 text-[12.5px] text-foreground focus:border-primary/50 focus:ring-2 focus:ring-primary/20 focus:outline-none disabled:cursor-not-allowed disabled:opacity-60";

function scanProgressPercent(progress: { bytesProcessed: number; totalBytes: number } | null): number | null {
  if (!progress || progress.totalBytes <= 0) return null;
  return Math.max(0, Math.min(100, (progress.bytesProcessed / progress.totalBytes) * 100));
}

function localError(code: string, message: string): EngineErrorPayload {
  return { code, message, recoverable: false };
}

function OperationProgressPanel({
  label,
  stage,
  bytesProcessed,
  totalBytes,
  filesFound,
  elapsedMs,
  percent,
  cancelling,
  onCancel
}: {
  label: string;
  stage: string;
  bytesProcessed: number;
  totalBytes: number;
  filesFound: number;
  elapsedMs: number;
  percent: number | null;
  cancelling: boolean;
  onCancel: () => void;
}) {
  return (
    <div className="rounded-xl border border-primary/20 bg-primary/[0.04] p-4">
      <div className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
        <div className="min-w-0">
          <p className="flex items-center gap-2 text-[12.5px] font-medium text-foreground">
            <Loader2 className="size-3.5 animate-spin text-primary" />
            {label}
          </p>
          <p className="mt-1 text-[11.5px] text-muted-foreground">
            {STAGE_LABEL[stage] ?? stage} · {formatBytes(bytesProcessed)} of {formatBytes(totalBytes)}
            {percent !== null ? ` (${percent.toFixed(1)}%)` : ""} · {formatCount(filesFound, "item")} ·{" "}
            {(elapsedMs / 1000).toFixed(1)}s elapsed
          </p>
        </div>
        <Button variant="outline" size="sm" onClick={onCancel} disabled={cancelling}>
          <Square className="size-3.5" />
          {cancelling ? "Cancelling…" : "Cancel"}
        </Button>
      </div>
      {percent !== null ? (
        <Progress value={percent} className="mt-3" aria-label={`${label} progress`} />
      ) : (
        <p className="mt-3 text-[11px] text-muted-foreground">
          Waiting for the engine to report measurable progress. No percentages are estimated.
        </p>
      )}
    </div>
  );
}

export function RecoveryPage() {
  const devicesQuery = useDevices();
  const engineStatus = useEngineStatus();
  const devices = devicesQuery.data?.devices ?? [];
  const info = engineStatus.data?.info ?? null;
  const engineReady = engineStatus.data?.state === "ready";

  const [deviceId, setDeviceId] = useState("");
  const [partitionId, setPartitionId] = useState<string | null>(null);

  const [mode, setMode] = useState<ScanMode>("quick");
  const [carvingMode, setCarvingMode] = useState<CarvingMode>("validated");
  const [includeDirectories, setIncludeDirectories] = useState(false);
  const [maxSizeMiB, setMaxSizeMiB] = useState("");
  const [localValidationError, setLocalValidationError] = useState<EngineErrorPayload | null>(null);
  const [scanStartError, setScanStartError] = useState<EngineErrorPayload | null>(null);
  const [imageOpenError, setImageOpenError] = useState<EngineErrorPayload | null>(null);

  const scanPartitions = useScanPartitions();
  const detectFilesystem = useDetectFilesystem();
  const startScan = useStartScan();
  const cancelScan = useCancelOperation();
  const openImage = useOpenImage();
  const pickFile = usePickFile();

  const [partitionTable, setPartitionTable] = useState<PartitionTable | null>(null);
  const [partitionProbeError, setPartitionProbeError] = useState<EngineErrorPayload | null>(null);
  const [detectedFilesystem, setDetectedFilesystem] = useState<FileSystemInfo | null | undefined>(
    undefined
  );
  const [fsProbeError, setFsProbeError] = useState<EngineErrorPayload | null>(null);

  const [scanOperationId, setScanOperationId] = useState<string | null>(null);
  const [scanCancelRequested, setScanCancelRequested] = useState(false);
  const [scanCancelError, setScanCancelError] = useState<EngineErrorPayload | null>(null);

  const [search, setSearch] = useState("");
  const [kindFilter, setKindFilter] = useState<"all" | FileKind>("all");
  const [deletedOnly, setDeletedOnly] = useState(false);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(new Set());

  const [previewFile, setPreviewFile] = useState<RecoverableFile | null>(null);
  const [previewOpen, setPreviewOpen] = useState(false);

  const [destination, setDestination] = useState("");
  const [preserveStructure, setPreserveStructure] = useState(true);
  const [overwriteExisting, setOverwriteExisting] = useState(false);
  const [exportOperationId, setExportOperationId] = useState<string | null>(null);
  const [exportLocalError, setExportLocalError] = useState<EngineErrorPayload | null>(null);
  const [exportStartError, setExportStartError] = useState<EngineErrorPayload | null>(null);
  const [exportCancelRequested, setExportCancelRequested] = useState(false);
  const [exportCancelError, setExportCancelError] = useState<EngineErrorPayload | null>(null);

  const pickDirectory = usePickDirectory();
  const exportFiles = useExportFiles();
  const cancelExport = useCancelOperation();

  const scanOperation = useOperation(scanOperationId);
  const scanResult = scanOperation?.terminal?.kind === "scan" ? scanOperation.terminal.result : null;
  const scanOperationError =
    scanOperation?.terminal?.kind === "error" ? scanOperation.terminal.error : null;
  const scanRunning = Boolean(scanOperationId) && scanOperation?.terminal == null;
  const scanProgress = scanOperation?.progress ?? null;
  const scanPercent = scanProgressPercent(scanProgress);

  const exportOperation = useOperation(exportOperationId);
  const exportReport =
    exportOperation?.terminal?.kind === "export" ? exportOperation.terminal.result : null;
  const exportOperationError =
    exportOperation?.terminal?.kind === "error" ? exportOperation.terminal.error : null;
  const exportRunning = Boolean(exportOperationId) && exportOperation?.terminal == null;
  const exportProgress = exportOperation?.progress ?? null;
  const exportPercent = scanProgressPercent(exportProgress);

  const busy = scanRunning || exportRunning;

  useEffect(() => {
    if (devices.length === 0) {
      if (deviceId) {
        setDeviceId("");
        setPartitionId(null);
      }
      return;
    }
    if (!devices.some((device) => device.id === deviceId)) {
      setDeviceId(devices[0].id);
      setPartitionId(null);
    }
  }, [devices, deviceId]);

  const activeScanId = scanResult?.scanId ?? null;
  useEffect(() => {
    setSelectedIds(new Set());
    setPreviewOpen(false);
    setPreviewFile(null);
  }, [activeScanId]);

  const resetProbe = () => {
    setPartitionTable(null);
    setPartitionProbeError(null);
    setDetectedFilesystem(undefined);
    setFsProbeError(null);
  };

  const resetWorkflowOutputs = () => {
    setScanOperationId(null);
    setScanStartError(null);
    setLocalValidationError(null);
    setScanCancelRequested(false);
    setScanCancelError(null);
    setSelectedIds(new Set());
    setPreviewOpen(false);
    setPreviewFile(null);
    setExportOperationId(null);
    setExportLocalError(null);
    setExportStartError(null);
    setExportCancelError(null);
    setExportCancelRequested(false);
    setSearch("");
    setKindFilter("all");
    setDeletedOnly(false);
  };

  const handleDeviceChange = (nextDeviceId: string) => {
    if (busy) return;
    setDeviceId(nextDeviceId);
    setPartitionId(null);
    resetProbe();
    resetWorkflowOutputs();
  };

  const handlePartitionChange = (nextPartitionId: string | null) => {
    if (busy) return;
    setPartitionId(nextPartitionId);
    resetProbe();
    resetWorkflowOutputs();
  };

  const handleProbe = async () => {
    if (!deviceId) return;
    resetProbe();
    await Promise.allSettled([
      scanPartitions
        .mutateAsync(deviceId)
        .then((table) => setPartitionTable(table))
        .catch((error: unknown) => setPartitionProbeError(toEngineErrorPayload(error))),
      detectFilesystem
        .mutateAsync({ deviceId, partitionId: partitionId ?? null })
        .then((response) => setDetectedFilesystem(response.filesystem))
        .catch((error: unknown) => setFsProbeError(toEngineErrorPayload(error)))
    ]);
  };

  const handleOpenImage = async () => {
    if (busy) return;
    setImageOpenError(null);
    try {
      const picked = await pickFile.mutateAsync("Open disk image");
      if (!picked.path) return;
      const device = await openImage.mutateAsync({ path: picked.path });
      setDeviceId(device.id);
      setPartitionId(null);
      resetProbe();
      resetWorkflowOutputs();
    } catch (error) {
      setImageOpenError(toEngineErrorPayload(error));
    }
  };

  const handleStartScan = async () => {
    setLocalValidationError(null);
    setScanStartError(null);
    setScanCancelError(null);
    if (!deviceId) {
      setLocalValidationError(localError("INVALID_ARGUMENT", "Select a source device before scanning."));
      return;
    }
    let maxFileSizeBytes: number | null = null;
    if (mode === "signature" && maxSizeMiB.trim() !== "") {
      const value = Number(maxSizeMiB);
      if (!Number.isFinite(value) || value <= 0) {
        setLocalValidationError(
          localError("INVALID_ARGUMENT", "Maximum carved file size must be a positive number of MiB.")
        );
        return;
      }
      const bytes = Math.floor(value * 1024 * 1024);
      if (bytes <= 0) {
        setLocalValidationError(
          localError("INVALID_ARGUMENT", "Maximum carved file size is too small.")
        );
        return;
      }
      maxFileSizeBytes = bytes;
    }

    setScanOperationId(null);
    setScanCancelRequested(false);
    setSelectedIds(new Set());
    setPreviewOpen(false);
    setPreviewFile(null);
    setExportOperationId(null);
    setExportLocalError(null);
    setExportStartError(null);
    setExportCancelError(null);
    setExportCancelRequested(false);
    setSearch("");
    setKindFilter("all");
    setDeletedOnly(false);

    const input: ScanStartInput = {
      deviceId,
      partitionId: partitionId ?? null,
      mode,
      includeDirectories: mode === "signature" ? false : includeDirectories,
      ...(mode === "quick" ? {} : { carvingMode }),
      ...(maxFileSizeBytes !== null ? { maxFileSizeBytes } : {})
    };
    try {
      const started = await startScan.mutateAsync(input);
      ensureOperation(started.operationId);
      setScanOperationId(started.operationId);
    } catch (error) {
      setScanStartError(toEngineErrorPayload(error));
    }
  };

  const handleCancelScan = async () => {
    if (!scanOperationId) return;
    setScanCancelError(null);
    setScanCancelRequested(true);
    try {
      await cancelScan.mutateAsync(scanOperationId);
    } catch (error) {
      setScanCancelRequested(false);
      setScanCancelError(toEngineErrorPayload(error));
    }
  };

  const filteredFiles = useMemo(() => {
    const query = search.trim().toLowerCase();
    return (scanResult?.files ?? []).filter((file) => {
      if (kindFilter !== "all" && file.kind !== kindFilter) return false;
      if (deletedOnly && !file.deleted) return false;
      if (!query) return true;
      return (
        file.name.toLowerCase().includes(query) ||
        (file.originalPath ?? "").toLowerCase().includes(query) ||
        file.id.toLowerCase().includes(query)
      );
    });
  }, [scanResult, search, kindFilter, deletedOnly]);

  const toggleFile = (fileId: string) => {
    setSelectedIds((current) => {
      const next = new Set(current);
      if (next.has(fileId)) next.delete(fileId);
      else next.add(fileId);
      return next;
    });
  };

  const toggleAllFiltered = (selected: boolean) => {
    setSelectedIds((current) => {
      const next = new Set(current);
      for (const file of filteredFiles) {
        if (selected) next.add(file.id);
        else next.delete(file.id);
      }
      return next;
    });
  };

  const handlePickDestination = async () => {
    setExportStartError(null);
    try {
      const result = await pickDirectory.mutateAsync("Choose recovery destination folder");
      if (result.path) setDestination(result.path);
    } catch (error) {
      setExportStartError(toEngineErrorPayload(error));
    }
  };

  const handleExport = async () => {
    setExportLocalError(null);
    setExportStartError(null);
    setExportCancelError(null);
    setExportCancelRequested(false);
    if (!scanResult) {
      setExportLocalError(localError("INVALID_ARGUMENT", "Run a scan before exporting files."));
      return;
    }
    if (selectedIds.size === 0) {
      setExportLocalError(localError("INVALID_ARGUMENT", "Select at least one file to export."));
      return;
    }
    if (!destination.trim()) {
      setExportLocalError(
        localError("DESTINATION_REJECTED", "Choose a destination folder or enter a path.")
      );
      return;
    }
    try {
      const started = await exportFiles.mutateAsync({
        scanId: scanResult.scanId,
        fileIds: [...selectedIds],
        destination: destination.trim(),
        preserveDirectoryStructure: preserveStructure,
        overwriteExisting
      });
      ensureOperation(started.operationId);
      setExportOperationId(started.operationId);
    } catch (error) {
      setExportStartError(toEngineErrorPayload(error));
    }
  };

  const handleCancelExport = async () => {
    if (!exportOperationId) return;
    setExportCancelError(null);
    setExportCancelRequested(true);
    try {
      await cancelExport.mutateAsync(exportOperationId);
    } catch (error) {
      setExportCancelRequested(false);
      setExportCancelError(toEngineErrorPayload(error));
    }
  };

  const selectedMode = SCAN_MODES.find((entry) => entry.id === mode) ?? SCAN_MODES[0];
  const engineFatalError = engineStatus.data?.state === "error" ? engineStatus.data.error : null;
  const modeCapability =
    mode === "quick"
      ? info?.capabilities.quickScan
      : mode === "deep"
        ? info?.capabilities.deepScan
        : info?.capabilities.signatureScan;

  return (
    <div className="space-y-5">
      <section className="glass-panel relative overflow-hidden rounded-[22px] p-6 sm:p-8">
        <div className="pointer-events-none absolute -top-32 right-0 h-80 w-80 rounded-full bg-accent/[0.12] blur-3xl" />
        <div className="relative flex flex-col gap-5 lg:flex-row lg:items-start lg:justify-between">
          <div className="max-w-3xl">
            <Badge variant={info?.capabilities.quickScan ? "success" : "warning"}>
              <ShieldCheck className="size-3" />
              {info?.capabilities.quickScan
                ? "Read-only scanning, preview and verified export"
                : "Scanning capability unavailable in this engine"}
            </Badge>
            <h1 className="mt-4 text-2xl font-semibold tracking-tight text-foreground sm:text-3xl">
              Scan deleted files without writing to the source
            </h1>
            <p className="mt-3 text-[13px] leading-relaxed text-muted-foreground">
              Every scan opens the selected device or partition read-only. Progress, files, previews and recovery
              reports come directly from the native engine; nothing on this screen is simulated or pre-filled.
            </p>
          </div>
          <div className="grid w-full max-w-sm shrink-0 gap-2 rounded-2xl border border-border bg-black/25 p-4">
            <div className="flex items-center justify-between text-[11px]">
              <span className="text-muted-foreground">Connected devices</span>
              <span className="font-mono text-secondary-foreground">
                {devicesQuery.data ? devices.length : "—"}
              </span>
            </div>
            <Separator />
            <div className="flex items-center justify-between text-[11px]">
              <span className="text-muted-foreground">Engine state</span>
              <span className="font-mono text-secondary-foreground">
                {engineStatus.data?.state ?? "starting"}
              </span>
            </div>
            <Separator />
            <div className="flex items-center justify-between text-[11px]">
              <span className="text-muted-foreground">Quick / Deep / Signature</span>
              <div className="flex gap-1">
                {(["quickScan", "deepScan", "signatureScan"] as const).map((key) => (
                  <Badge
                    key={key}
                    variant={info?.capabilities[key] ? "success" : "muted"}
                    className="text-[10px]"
                  >
                    {info ? (info.capabilities[key] ? "✓" : "✕") : "—"}
                  </Badge>
                ))}
              </div>
            </div>
          </div>
        </div>
      </section>

      {engineFatalError && <ErrorNotice error={engineFatalError} />}

      {devicesQuery.isError && (
        <ErrorNotice error={toEngineErrorPayload(devicesQuery.error)} />
      )}

      <section className="glass-subtle rounded-2xl p-5">
        <div className="mb-4 flex flex-wrap items-center justify-between gap-2">
          <div>
            <h2 className="text-[14.5px] font-semibold text-foreground">1 · Source</h2>
            <p className="mt-0.5 text-xs text-muted-foreground">
              Pick a device or partition, or open a disk image (.img/.raw/.dd) to scan without touching hardware. The
              system disk and access state are flagged before any scan.
            </p>
          </div>
          <div className="flex flex-wrap gap-2">
            <Button
              variant="outline"
              size="sm"
              onClick={() => void handleOpenImage()}
              disabled={busy || openImage.isPending || pickFile.isPending}
            >
              {openImage.isPending || pickFile.isPending ? (
                <Loader2 className="size-3.5 animate-spin" />
              ) : (
                <FolderOpen className="size-3.5" />
              )}
              Open disk image
            </Button>
            <Button
              variant="secondary"
              size="sm"
              onClick={() => void handleProbe()}
              disabled={!deviceId || busy || scanPartitions.isPending || detectFilesystem.isPending}
            >
              {scanPartitions.isPending || detectFilesystem.isPending ? (
                <Loader2 className="size-3.5 animate-spin" />
              ) : (
                <Search className="size-3.5" />
              )}
              Probe partitions &amp; filesystem
            </Button>
          </div>
        </div>

        {imageOpenError && <ErrorNotice error={imageOpenError} className="mb-3" />}

        <SourceSelector
          devices={devices}
          deviceId={deviceId}
          partitionId={partitionId}
          onDeviceChange={handleDeviceChange}
          onPartitionChange={handlePartitionChange}
          disabled={busy}
        />

        {(partitionTable || detectedFilesystem !== undefined || partitionProbeError || fsProbeError) && (
          <div className="mt-4 space-y-3 border-t border-border/60 pt-4">
            {partitionProbeError && <ErrorNotice error={partitionProbeError} />}
            {partitionTable && (
              <div className="rounded-xl border border-border bg-black/20 p-3.5">
                <p className="text-[11.5px] font-medium text-foreground">
                  Partition table:{" "}
                  <span className="font-mono uppercase text-primary">{partitionTable.scheme}</span> ·{" "}
                  <span className="text-muted-foreground">
                    {formatCount(partitionTable.entries.length, "entry", "entries")}
                  </span>
                </p>
                {partitionTable.entries.length === 0 ? (
                  <p className="mt-1.5 text-[11px] text-muted-foreground">
                    No partition entries were found on this device. It may be unpartitioned or use an unsupported
                    scheme.
                  </p>
                ) : (
                  <div className="mt-2.5 overflow-x-auto">
                    <table className="w-full min-w-[460px] text-left text-[11.5px]">
                      <thead className="text-[10px] tracking-wide text-muted-foreground uppercase">
                        <tr>
                          <th className="py-1.5 pr-3 font-medium">#</th>
                          <th className="py-1.5 pr-3 font-medium">Type</th>
                          <th className="py-1.5 pr-3 font-medium">Name</th>
                          <th className="py-1.5 pr-3 text-right font-medium">Offset</th>
                          <th className="py-1.5 text-right font-medium">Size</th>
                        </tr>
                      </thead>
                      <tbody className="divide-y divide-border/50">
                        {partitionTable.entries.map((entry) => (
                          <tr key={`${entry.number}-${entry.offsetBytes}`}>
                            <td className="py-1.5 pr-3 font-mono text-secondary-foreground">{entry.number}</td>
                            <td className="py-1.5 pr-3 font-mono text-secondary-foreground">{entry.typeId}</td>
                            <td className="py-1.5 pr-3 text-muted-foreground">{entry.name ?? "—"}</td>
                            <td className="py-1.5 pr-3 text-right font-mono text-muted-foreground">
                              {entry.offsetBytes}
                            </td>
                            <td className="py-1.5 text-right font-mono text-secondary-foreground">
                              {formatBytes(entry.sizeBytes)}
                            </td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                )}
              </div>
            )}
            {fsProbeError && <ErrorNotice error={fsProbeError} />}
            {detectedFilesystem !== undefined && (
              <div className="flex flex-wrap items-center gap-2 rounded-xl border border-border bg-black/20 px-3.5 py-3 text-[11.5px]">
                <span className="text-muted-foreground">Filesystem detection:</span>
                {detectedFilesystem ? (
                  <>
                    <Badge variant="success" className="text-[10px] font-mono">
                      {detectedFilesystem.type}
                    </Badge>
                    <span className="text-muted-foreground">
                      Label: {detectedFilesystem.label ?? "—"} · UUID: {detectedFilesystem.uuid ?? "—"} · Mounts:{" "}
                      {detectedFilesystem.mountPoints.length > 0
                        ? detectedFilesystem.mountPoints.join(", ")
                        : "none"}
                    </span>
                  </>
                ) : (
                  <Badge variant="muted" className="text-[10px]">
                    No supported filesystem signature detected
                  </Badge>
                )}
              </div>
            )}
          </div>
        )}
      </section>

      <section className="glass-subtle rounded-2xl p-5">
        <h2 className="text-[14.5px] font-semibold text-foreground">2 · Scan</h2>
        <p className="mt-0.5 text-xs text-muted-foreground">{selectedMode.description}</p>

        <div className="mt-4 grid gap-4 lg:grid-cols-2">
          <label className="block space-y-1.5">
            <span className="text-[11px] font-medium tracking-wide text-muted-foreground uppercase">
              Scan mode
            </span>
            <select
              aria-label="Scan mode"
              className={SELECT_CLASS}
              value={mode}
              disabled={scanRunning}
              onChange={(event) => setMode(event.target.value as ScanMode)}
            >
              {SCAN_MODES.map((entry) => (
                <option key={entry.id} value={entry.id}>
                  {entry.label}
                </option>
              ))}
            </select>
          </label>

          {mode !== "quick" && (
            <label className="block space-y-1.5">
              <span className="text-[11px] font-medium tracking-wide text-muted-foreground uppercase">
                Carving validation
              </span>
              <select
                aria-label="Carving validation mode"
                className={SELECT_CLASS}
                value={carvingMode}
                disabled={scanRunning}
                onChange={(event) => setCarvingMode(event.target.value as CarvingMode)}
              >
                <option value="validated">Validated — require structural checks</option>
                <option value="conservative">Conservative — stricter boundaries</option>
              </select>
            </label>
          )}

          {mode === "signature" && (
            <label className="block space-y-1.5">
              <span className="text-[11px] font-medium tracking-wide text-muted-foreground uppercase">
                Max carved file size (MiB, optional)
              </span>
              <input
                type="number"
                min={1}
                step={1}
                aria-label="Max carved file size in MiB"
                value={maxSizeMiB}
                disabled={scanRunning}
                placeholder="Engine default (512 MiB)"
                onChange={(event) => setMaxSizeMiB(event.target.value)}
                className={SELECT_CLASS}
              />
            </label>
          )}
        </div>

        {mode !== "signature" && (
          <label className="mt-3 inline-flex items-center gap-2 text-[12px] text-secondary-foreground">
            <input
              type="checkbox"
              checked={includeDirectories}
              disabled={scanRunning}
              onChange={(event) => setIncludeDirectories(event.target.checked)}
              className="size-3.5 accent-primary"
            />
            Include directory entries in results
          </label>
        )}

        <div className="mt-4 flex flex-wrap items-center gap-2">
          <Button
            onClick={() => void handleStartScan()}
            disabled={!engineReady || !deviceId || !modeCapability || startScan.isPending || scanRunning}
          >
            {startScan.isPending || scanRunning ? (
              <Loader2 className="size-4 animate-spin" />
            ) : (
              <Play className="size-4" />
            )}
            {scanRunning ? "Scan running…" : "Start scan"}
          </Button>
          {mode === "signature" && !info?.capabilities.signatureScan && (
            <Badge variant="warning" className="text-[10px]">
              Signature scanning is unavailable in this engine
            </Badge>
          )}
          {mode === "deep" && !info?.capabilities.deepScan && (
            <Badge variant="warning" className="text-[10px]">
              Deep scanning is unavailable in this engine
            </Badge>
          )}
          {!engineReady && <Badge variant="warning" className="text-[10px]">Engine is not ready</Badge>}
        </div>

        {localValidationError && <ErrorNotice error={localValidationError} className="mt-3" />}
        {scanStartError && <ErrorNotice error={scanStartError} className="mt-3" />}
        {scanCancelError && <ErrorNotice error={scanCancelError} className="mt-3" />}

        {scanRunning && (
          <div className="mt-4">
            <OperationProgressPanel
              label="Scanning source read-only"
              stage={scanProgress?.stage ?? "initializing"}
              bytesProcessed={scanProgress?.bytesProcessed ?? 0}
              totalBytes={scanProgress?.totalBytes ?? 0}
              filesFound={scanProgress?.filesFound ?? 0}
              elapsedMs={scanProgress?.elapsedMs ?? 0}
              percent={scanPercent}
              cancelling={scanCancelRequested || cancelScan.isPending}
              onCancel={() => void handleCancelScan()}
            />
          </div>
        )}

        {scanOperationError && <ErrorNotice error={scanOperationError} className="mt-4" />}

        {scanResult && (
          <div className="mt-4 space-y-4">
            <div className="flex flex-wrap items-center gap-2 rounded-xl border border-success/20 bg-success/[0.05] px-3.5 py-3">
              <CheckCircle2 className="size-4 text-success" />
              <p className="text-[12px] text-secondary-foreground">
                {scanResult.cancelled ? "Scan cancelled" : "Scan completed"} ·{" "}
                {formatCount(scanResult.files.length, "file")} reported ·{" "}
                {formatBytes(scanResult.bytesScanned)} scanned · {(scanResult.elapsedMs / 1000).toFixed(1)}s
              </p>
              <Badge variant={scanResult.cancelled ? "warning" : "success"} className="ml-auto text-[10px]">
                {scanResult.cancelled ? "Partial result" : "Real result"}
              </Badge>
            </div>

            {scanResult.files.length === 0 ? (
              <p className="rounded-xl border border-dashed border-border px-4 py-6 text-center text-xs text-muted-foreground">
                No recoverable entries were reported by this scan. On SSDs, TRIM may have already discarded deleted
                data; overwritten files cannot be recovered.
              </p>
            ) : (
              <>
                <div className="flex flex-col gap-3 lg:flex-row lg:items-center">
                  <div className="relative max-w-md flex-1">
                    <Search className="pointer-events-none absolute top-1/2 left-3 size-3.5 -translate-y-1/2 text-muted-foreground" />
                    <input
                      type="search"
                      aria-label="Filter recovered files"
                      value={search}
                      onChange={(event) => setSearch(event.target.value)}
                      placeholder="Filter by name, path or id…"
                      className="h-9 w-full rounded-lg border border-input bg-black/25 pr-8 pl-9 text-[12.5px] text-foreground placeholder:text-muted-foreground/70 focus:border-primary/50 focus:ring-2 focus:ring-primary/20 focus:outline-none"
                    />
                    {search && (
                      <button
                        type="button"
                        aria-label="Clear file filter"
                        onClick={() => setSearch("")}
                        className="absolute top-1/2 right-2.5 grid size-5 -translate-y-1/2 place-items-center rounded-md text-muted-foreground hover:bg-white/5 hover:text-foreground"
                      >
                        <X className="size-3" />
                      </button>
                    )}
                  </div>
                  <select
                    aria-label="Filter by file kind"
                    value={kindFilter}
                    onChange={(event) => setKindFilter(event.target.value as "all" | FileKind)}
                    className="h-9 rounded-lg border border-input bg-black/25 px-3 text-[12px] text-foreground focus:border-primary/50 focus:outline-none lg:w-44"
                  >
                    {KIND_OPTIONS.map((option) => (
                      <option key={option.value} value={option.value}>
                        {option.label}
                      </option>
                    ))}
                  </select>
                  <label className="inline-flex items-center gap-2 text-[12px] text-secondary-foreground">
                    <input
                      type="checkbox"
                      checked={deletedOnly}
                      onChange={(event) => setDeletedOnly(event.target.checked)}
                      className="size-3.5 accent-primary"
                    />
                    Deleted only
                  </label>
                  <span className="ml-auto text-[11px] text-muted-foreground">
                    {formatCount(filteredFiles.length, "file")} shown · {selectedIds.size} selected
                  </span>
                </div>

                <FileResultsTable
                  files={filteredFiles}
                  selectedIds={selectedIds}
                  onToggle={toggleFile}
                  onToggleAll={toggleAllFiltered}
                  onPreview={(file) => {
                    setPreviewFile(file);
                    setPreviewOpen(true);
                  }}
                />
              </>
            )}
          </div>
        )}
      </section>

      {scanResult && (
        <section className="glass-subtle rounded-2xl p-5">
          <h2 className="text-[14.5px] font-semibold text-foreground">3 · Export selected files</h2>
          <p className="mt-0.5 text-xs text-muted-foreground">
            The destination must not be on the source device or any of its mount points. Each file is written to a
            temporary name, re-read and verified with SHA-256 before being reported.
          </p>

          <div className="mt-4 grid gap-4 lg:grid-cols-2">
            <div className="space-y-1.5">
              <span className="text-[11px] font-medium tracking-wide text-muted-foreground uppercase">
                Destination folder
              </span>
              <div className="flex gap-2">
                <input
                  type="text"
                  aria-label="Recovery destination folder"
                  value={destination}
                  disabled={exportRunning}
                  onChange={(event) => setDestination(event.target.value)}
                  placeholder="/path/outside/source/device"
                  className={SELECT_CLASS}
                />
                <Button
                  variant="secondary"
                  onClick={() => void handlePickDestination()}
                  disabled={exportRunning || pickDirectory.isPending}
                >
                  {pickDirectory.isPending ? (
                    <Loader2 className="size-3.5 animate-spin" />
                  ) : (
                    <FolderOpen className="size-3.5" />
                  )}
                  Browse
                </Button>
              </div>
            </div>
            <div className="space-y-2 pt-1 lg:pt-6">
              <label className="flex items-center gap-2 text-[12px] text-secondary-foreground">
                <input
                  type="checkbox"
                  checked={preserveStructure}
                  disabled={exportRunning}
                  onChange={(event) => setPreserveStructure(event.target.checked)}
                  className="size-3.5 accent-primary"
                />
                Preserve original directory structure
              </label>
              <label className="flex items-center gap-2 text-[12px] text-secondary-foreground">
                <input
                  type="checkbox"
                  checked={overwriteExisting}
                  disabled={exportRunning}
                  onChange={(event) => setOverwriteExisting(event.target.checked)}
                  className="size-3.5 accent-primary"
                />
                Overwrite existing destination files
              </label>
            </div>
          </div>

          <div className="mt-4 flex flex-wrap items-center gap-2">
            <Button
              onClick={() => void handleExport()}
              disabled={exportRunning || selectedIds.size === 0 || exportFiles.isPending || !destination.trim()}
            >
              {exportRunning || exportFiles.isPending ? (
                <Loader2 className="size-4 animate-spin" />
              ) : (
                <Download className="size-4" />
              )}
              Export {selectedIds.size > 0 ? selectedIds.size : ""} selected file
              {selectedIds.size === 1 ? "" : "s"}
            </Button>
            {selectedIds.size === 0 && (
              <span className="text-[11px] text-muted-foreground">
                Select files in the results table to enable export.
              </span>
            )}
          </div>

          {exportLocalError && <ErrorNotice error={exportLocalError} className="mt-3" />}
          {exportStartError && <ErrorNotice error={exportStartError} className="mt-3" />}
          {exportCancelError && <ErrorNotice error={exportCancelError} className="mt-3" />}

          {exportRunning && (
            <div className="mt-4">
              <OperationProgressPanel
                label="Exporting and verifying recovered files"
                stage={exportProgress?.stage ?? "exporting"}
                bytesProcessed={exportProgress?.bytesProcessed ?? 0}
                totalBytes={exportProgress?.totalBytes ?? 0}
                filesFound={exportProgress?.filesFound ?? 0}
                elapsedMs={exportProgress?.elapsedMs ?? 0}
                percent={exportPercent}
                cancelling={exportCancelRequested || cancelExport.isPending}
                onCancel={() => void handleCancelExport()}
              />
            </div>
          )}

          {exportOperationError && <ErrorNotice error={exportOperationError} className="mt-4" />}

          {exportReport && (
            <div className="mt-4 space-y-3">
              <div className="rounded-xl border border-success/20 bg-success/[0.05] px-4 py-3">
                <p className="text-[12.5px] font-medium text-foreground">
                  Export report · {exportReport.recovered} recovered, {exportReport.failed} failed of{" "}
                  {exportReport.requested} requested
                </p>
                <p className="mt-1 font-mono text-[11px] break-all text-muted-foreground">
                  Destination: {exportReport.destination}
                </p>
              </div>
              <div className="overflow-x-auto rounded-xl border border-border bg-black/20">
                <table className="w-full min-w-[640px] text-left text-[11.5px]">
                  <thead className="border-b border-border text-[10px] tracking-wide text-muted-foreground uppercase">
                    <tr>
                      <th className="px-3 py-2 font-medium">File</th>
                      <th className="px-3 py-2 font-medium">Destination</th>
                      <th className="px-3 py-2 text-right font-medium">Bytes</th>
                      <th className="px-3 py-2 font-medium">SHA-256</th>
                      <th className="px-3 py-2 font-medium">Outcome</th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-border/50">
                    {exportReport.items.map((item, index) => {
                      const source = scanResult.files.find((file) => file.id === item.fileId);
                      return (
                        <tr key={`${item.fileId}-${index}`}>
                          <td className="px-3 py-2 text-foreground">
                            <p className="max-w-[180px] truncate font-medium">
                              {source?.name ?? item.fileId}
                            </p>
                            {item.error && (
                              <p className="mt-0.5 max-w-[260px] text-[10.5px] break-words text-warning">
                                {item.error}
                              </p>
                            )}
                          </td>
                          <td className="max-w-[260px] px-3 py-2 font-mono text-[10.5px] break-all text-muted-foreground">
                            {item.destination}
                          </td>
                          <td className="px-3 py-2 text-right font-mono text-secondary-foreground">
                            {formatBytes(item.bytesWritten)}
                          </td>
                          <td className="px-3 py-2 font-mono text-[10px] text-muted-foreground">
                            {item.verifiedSha256 ? `${item.verifiedSha256.slice(0, 16)}…` : "—"}
                          </td>
                          <td className="px-3 py-2">
                            <Badge variant={item.success ? "success" : "danger"} className="text-[10px]">
                              {item.success ? "Verified" : "Failed"}
                            </Badge>
                          </td>
                        </tr>
                      );
                    })}
                  </tbody>
                </table>
              </div>
            </div>
          )}
        </section>
      )}

      <FilePreviewDialog
        open={previewOpen}
        onOpenChange={setPreviewOpen}
        scanId={scanResult?.scanId ?? null}
        file={previewFile}
      />
    </div>
  );
}
