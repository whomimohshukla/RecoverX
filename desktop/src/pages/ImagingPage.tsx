import { useEffect, useState } from "react";
import { AlertTriangle, CheckCircle2, Disc, FolderOpen, Loader2, Play, ShieldCheck, Square } from "lucide-react";

import type { EngineErrorPayload } from "@shared/contracts";
import { ErrorNotice } from "@/components/ErrorNotice";
import { SourceSelector } from "@/components/SourceSelector";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Progress } from "@/components/ui/progress";
import { Separator } from "@/components/ui/separator";
import { formatBytes } from "@/lib/format";
import {
  useCancelOperation,
  useDevices,
  useEngineStatus,
  useOpenImage,
  usePickFile,
  useSaveFile,
  useStartImaging
} from "@/lib/queries";
import { toEngineErrorPayload } from "@/lib/recoverx";
import { ensureOperation, useOperation } from "@/stores/operation-store";

const STAGE_LABEL: Record<string, string> = {
  initializing: "Initializing read-only reader",
  imaging: "Copying source blocks to image",
  verifying: "Verifying image hash",
  completed: "Completed",
  cancelled: "Cancelled"
};

const SELECT_CLASS =
  "h-9 w-full rounded-lg border border-input bg-black/25 px-3 text-[12.5px] text-foreground focus:border-primary/50 focus:ring-2 focus:ring-primary/20 focus:outline-none disabled:cursor-not-allowed disabled:opacity-60";

const BLOCK_SIZE_OPTIONS = [
  { value: "4096", label: "4 KiB" },
  { value: "65536", label: "64 KiB" },
  { value: "1048576", label: "1 MiB (default)" },
  { value: "4194304", label: "4 MiB" }
];

function localError(code: string, message: string): EngineErrorPayload {
  return { code, message, recoverable: false };
}

export function ImagingPage() {
  const engineStatus = useEngineStatus();
  const devicesQuery = useDevices();
  const devices = devicesQuery.data?.devices ?? [];
  const info = engineStatus.data?.info ?? null;
  const engineReady = engineStatus.data?.state === "ready";

  const [deviceId, setDeviceId] = useState("");
  const [partitionId, setPartitionId] = useState<string | null>(null);
  const [destination, setDestination] = useState("");
  const [blockSize, setBlockSize] = useState("1048576");
  const [verifyAfterWrite, setVerifyAfterWrite] = useState(true);
  const [operationId, setOperationId] = useState<string | null>(null);
  const [validationError, setValidationError] = useState<EngineErrorPayload | null>(null);
  const [startError, setStartError] = useState<EngineErrorPayload | null>(null);
  const [cancelRequested, setCancelRequested] = useState(false);
  const [cancelError, setCancelError] = useState<EngineErrorPayload | null>(null);
  const [imageOpenError, setImageOpenError] = useState<EngineErrorPayload | null>(null);

  const startImaging = useStartImaging();
  const cancelOperation = useCancelOperation();
  const saveFile = useSaveFile();
  const openImage = useOpenImage();
  const pickFile = usePickFile();
  const operation = useOperation(operationId);
  const running = Boolean(operationId) && operation?.terminal == null;
  const progress = operation?.progress ?? null;
  const report = operation?.terminal?.kind === "imaging" ? operation.terminal.result : null;
  const operationError = operation?.terminal?.kind === "error" ? operation.terminal.error : null;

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

  const selectedDevice = devices.find((device) => device.id === deviceId) ?? null;
  const selectedPartition = selectedDevice?.partitions.find((entry) => entry.id === partitionId) ?? null;
  const targetName = selectedPartition?.name ?? selectedDevice?.name ?? "source";

  const handleDeviceChange = (nextDeviceId: string) => {
    if (running) return;
    setDeviceId(nextDeviceId);
    setPartitionId(null);
    setValidationError(null);
    setStartError(null);
    setOperationId(null);
    setCancelRequested(false);
    setCancelError(null);
  };

  const handlePartitionChange = (nextPartitionId: string | null) => {
    if (running) return;
    setPartitionId(nextPartitionId);
    setValidationError(null);
    setStartError(null);
    setOperationId(null);
    setCancelRequested(false);
    setCancelError(null);
  };

  const handleOpenImage = async () => {
    if (running) return;
    setImageOpenError(null);
    try {
      const picked = await pickFile.mutateAsync("Open disk image");
      if (!picked.path) return;
      const device = await openImage.mutateAsync({ path: picked.path });
      setDeviceId(device.id);
      setPartitionId(null);
      setOperationId(null);
      setValidationError(null);
      setStartError(null);
    } catch (error) {
      setImageOpenError(toEngineErrorPayload(error));
    }
  };

  const handlePickDestination = async () => {
    setValidationError(null);
    setStartError(null);
    try {
      const result = await saveFile.mutateAsync({
        title: "Save disk image as",
        defaultPath: `${targetName}.img`
      });
      if (result.path) setDestination(result.path);
    } catch (error) {
      setStartError(toEngineErrorPayload(error));
    }
  };

  const handleStart = async () => {
    setValidationError(null);
    setStartError(null);
    setCancelError(null);
    setCancelRequested(false);
    if (!deviceId) {
      setValidationError(localError("INVALID_ARGUMENT", "Select a source device to image."));
      return;
    }
    if (!destination.trim()) {
      setValidationError(
        localError("DESTINATION_REJECTED", "Choose a destination filename for the disk image.")
      );
      return;
    }
    const parsedBlockSize = Number(blockSize);
    if (!Number.isInteger(parsedBlockSize) || parsedBlockSize < 512 || parsedBlockSize % 512 !== 0) {
      setValidationError(
        localError("INVALID_ARGUMENT", "Block size must be a multiple of 512 bytes.")
      );
      return;
    }

    setOperationId(null);
    try {
      const started = await startImaging.mutateAsync({
        deviceId,
        partitionId: partitionId ?? null,
        destination: destination.trim(),
        blockSize: parsedBlockSize,
        verifyAfterWrite
      });
      ensureOperation(started.operationId);
      setOperationId(started.operationId);
    } catch (error) {
      setStartError(toEngineErrorPayload(error));
    }
  };

  const handleCancel = async () => {
    if (!operationId) return;
    setCancelError(null);
    setCancelRequested(true);
    try {
      await cancelOperation.mutateAsync(operationId);
    } catch (error) {
      setCancelRequested(false);
      setCancelError(toEngineErrorPayload(error));
    }
  };

  const percent =
    progress && progress.totalBytes > 0
      ? Math.max(0, Math.min(100, (progress.bytesProcessed / progress.totalBytes) * 100))
      : null;

  const fatalEngineError = engineStatus.data?.state === "error" ? engineStatus.data.error : null;

  return (
    <div className="space-y-5">
      <section className="glass-panel relative overflow-hidden rounded-[22px] p-6 sm:p-8">
        <div className="pointer-events-none absolute -top-28 right-4 h-72 w-72 rounded-full bg-primary/[0.1] blur-3xl" />
        <div className="relative flex flex-col gap-5 lg:flex-row lg:items-start lg:justify-between">
          <div className="max-w-3xl">
            <Badge variant={info?.capabilities.diskImaging ? "success" : "warning"}>
              <ShieldCheck className="size-3" />
              {info?.capabilities.diskImaging
                ? "Forensic read-only disk imaging"
                : "Disk imaging unavailable in this engine"}
            </Badge>
            <h1 className="mt-4 text-2xl font-semibold tracking-tight text-foreground sm:text-3xl">
              Image a failing or valuable drive without modifying it
            </h1>
            <p className="mt-3 text-[13px] leading-relaxed text-muted-foreground">
              Imaging streams blocks from the source through the read-only block reader into a verified image file.
              Unreadable blocks are zero-filled and recorded in a bad-block map; the image is renamed into place only
              after it is complete and, when requested, its hash matches.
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
              <span className="text-muted-foreground">Disk imaging capability</span>
              <Badge
                variant={info?.capabilities.diskImaging ? "success" : "muted"}
                className="text-[10px]"
              >
                {info ? (info.capabilities.diskImaging ? "Available" : "Unavailable") : "—"}
              </Badge>
            </div>
          </div>
        </div>
      </section>

      {fatalEngineError && <ErrorNotice error={fatalEngineError} />}
      {devicesQuery.isError && <ErrorNotice error={toEngineErrorPayload(devicesQuery.error)} />}

      <section className="glass-subtle rounded-2xl p-5">
        <div className="mb-4 flex flex-wrap items-start justify-between gap-2">
          <div>
            <h2 className="text-[14.5px] font-semibold text-foreground">1 · Source</h2>
            <p className="mt-0.5 text-xs text-muted-foreground">
              Select a physical disk, volume or partition, or open an existing disk image. The source is never written
              to.
            </p>
          </div>
          <Button
            variant="outline"
            size="sm"
            onClick={() => void handleOpenImage()}
            disabled={running || openImage.isPending || pickFile.isPending}
          >
            {openImage.isPending || pickFile.isPending ? (
              <Loader2 className="size-3.5 animate-spin" />
            ) : (
              <FolderOpen className="size-3.5" />
            )}
            Open disk image
          </Button>
        </div>
        {imageOpenError && <ErrorNotice error={imageOpenError} className="mb-3" />}
        <SourceSelector
          devices={devices}
          deviceId={deviceId}
          partitionId={partitionId}
          onDeviceChange={handleDeviceChange}
          onPartitionChange={handlePartitionChange}
          disabled={running}
        />
      </section>

      <section className="glass-subtle rounded-2xl p-5">
        <h2 className="text-[14.5px] font-semibold text-foreground">2 · Image output</h2>
        <p className="mt-0.5 text-xs text-muted-foreground">
          The destination directory must be writable and outside every mount point of the source device. An existing
          file is rejected rather than overwritten.
        </p>

        <div className="mt-4 grid gap-4 lg:grid-cols-2">
          <div className="space-y-1.5">
            <span className="text-[11px] font-medium tracking-wide text-muted-foreground uppercase">
              Image file path
            </span>
            <div className="flex gap-2">
              <input
                type="text"
                aria-label="Disk image destination"
                value={destination}
                disabled={running}
                onChange={(event) => setDestination(event.target.value)}
                placeholder="/path/outside/source/device.img"
                className={SELECT_CLASS}
              />
              <Button
                variant="secondary"
                onClick={() => void handlePickDestination()}
                disabled={running || saveFile.isPending}
              >
                {saveFile.isPending ? (
                  <Loader2 className="size-3.5 animate-spin" />
                ) : (
                  <FolderOpen className="size-3.5" />
                )}
                Browse
              </Button>
            </div>
          </div>

          <label className="block space-y-1.5">
            <span className="text-[11px] font-medium tracking-wide text-muted-foreground uppercase">
              Block size
            </span>
            <select
              aria-label="Imaging block size"
              value={blockSize}
              disabled={running}
              onChange={(event) => setBlockSize(event.target.value)}
              className={SELECT_CLASS}
            >
              {BLOCK_SIZE_OPTIONS.map((option) => (
                <option key={option.value} value={option.value}>
                  {option.label}
                </option>
              ))}
            </select>
          </label>
        </div>

        <label className="mt-4 inline-flex items-start gap-2 text-[12px] text-secondary-foreground">
          <input
            type="checkbox"
            checked={verifyAfterWrite}
            disabled={running}
            onChange={(event) => setVerifyAfterWrite(event.target.checked)}
            className="mt-0.5 size-3.5 accent-primary"
          />
          <span>
            Verify the complete image hash after writing
            <span className="mt-0.5 block text-[11px] text-muted-foreground">
              Reads the image back and compares SHA-256 with the source stream before finalizing the filename.
            </span>
          </span>
        </label>

        <div className="mt-4 flex flex-wrap items-center gap-2">
          <Button
            onClick={() => void handleStart()}
            disabled={
              !engineReady ||
              !deviceId ||
              !info?.capabilities.diskImaging ||
              startImaging.isPending ||
              running
            }
          >
            {startImaging.isPending || running ? (
              <Loader2 className="size-4 animate-spin" />
            ) : (
              <Play className="size-4" />
            )}
            {running ? "Imaging…" : "Start imaging"}
          </Button>
          {!engineReady && <Badge variant="warning" className="text-[10px]">Engine is not ready</Badge>}
          {info && !info.capabilities.diskImaging && (
            <Badge variant="warning" className="text-[10px]">
              Disk imaging is disabled in this engine build
            </Badge>
          )}
        </div>

        {validationError && <ErrorNotice error={validationError} className="mt-3" />}
        {startError && <ErrorNotice error={startError} className="mt-3" />}
        {cancelError && <ErrorNotice error={cancelError} className="mt-3" />}

        {running && (
          <div className="mt-4 rounded-xl border border-primary/20 bg-primary/[0.04] p-4">
            <div className="flex flex-col gap-3 sm:flex-row sm:items-center sm:justify-between">
              <div>
                <p className="flex items-center gap-2 text-[12.5px] font-medium text-foreground">
                  <Loader2 className="size-3.5 animate-spin text-primary" />
                  Imaging source read-only
                </p>
                <p className="mt-1 text-[11.5px] text-muted-foreground">
                  {STAGE_LABEL[progress?.stage ?? "initializing"] ?? progress?.stage ?? "Starting"} ·{" "}
                  {formatBytes(progress?.bytesProcessed ?? 0)} of {formatBytes(progress?.totalBytes ?? 0)}
                  {percent !== null ? ` (${percent.toFixed(1)}%)` : ""} ·{" "}
                  {((progress?.elapsedMs ?? 0) / 1000).toFixed(1)}s elapsed
                </p>
              </div>
              <Button
                variant="outline"
                size="sm"
                onClick={() => void handleCancel()}
                disabled={cancelRequested || cancelOperation.isPending}
              >
                <Square className="size-3.5" />
                {cancelRequested || cancelOperation.isPending ? "Cancelling…" : "Cancel"}
              </Button>
            </div>
            {percent !== null ? (
              <Progress value={percent} className="mt-3" aria-label="Disk imaging progress" />
            ) : (
              <p className="mt-3 text-[11px] text-muted-foreground">
                Waiting for the engine to report measurable progress. No percentages are estimated.
              </p>
            )}
          </div>
        )}

        {operationError && <ErrorNotice error={operationError} className="mt-4" />}

        {report && (
          <div className="mt-4 space-y-3">
            <div
              className={`rounded-xl border px-4 py-3 ${
                report.cancelled
                  ? "border-warning/25 bg-warning/[0.06]"
                  : "border-success/20 bg-success/[0.05]"
              }`}
            >
              <div className="flex flex-wrap items-center gap-2">
                {report.cancelled ? (
                  <AlertTriangle className="size-4 text-warning" />
                ) : (
                  <CheckCircle2 className="size-4 text-success" />
                )}
                <p className="text-[12.5px] font-medium text-foreground">
                  {report.cancelled ? "Imaging cancelled" : "Imaging completed"}
                </p>
                <Badge variant={report.verified ? "success" : "warning"} className="ml-auto text-[10px]">
                  {report.verified ? "Hash verified" : "Not verified"}
                </Badge>
              </div>
              <div className="mt-3 grid gap-2 text-[11.5px] sm:grid-cols-2">
                <div className="sm:col-span-2">
                  <span className="text-muted-foreground">Image file: </span>
                  <span className="font-mono break-all text-secondary-foreground">{report.destination}</span>
                </div>
                <div>
                  <span className="text-muted-foreground">Bytes written: </span>
                  <span className="font-mono text-secondary-foreground">
                    {formatBytes(report.bytesWritten)}
                  </span>
                </div>
                <div>
                  <span className="text-muted-foreground">Bad sectors zero-filled: </span>
                  <span className="font-mono text-secondary-foreground">{report.badSectors}</span>
                </div>
                {report.mapFile && (
                  <div className="sm:col-span-2">
                    <span className="text-muted-foreground">Bad-block map: </span>
                    <span className="font-mono break-all text-secondary-foreground">{report.mapFile}</span>
                  </div>
                )}
              </div>
              {!report.verified && !report.cancelled && (
                <p className="mt-2 text-[11px] text-muted-foreground">
                  Post-write hash verification was not performed, so the image was written but not verified.
                </p>
              )}
              {report.badSectors > 0 && (
                <p className="mt-2 text-[11px] leading-relaxed text-muted-foreground">
                  Unreadable blocks were replaced with zeros in the image and listed in the bad-block map. The original
                  data in those ranges could not be read from the source.
                </p>
              )}
            </div>
          </div>
        )}
      </section>

      <section className="glass-subtle flex items-start gap-3 rounded-2xl p-5">
        <AlertTriangle className="mt-0.5 size-4 shrink-0 text-warning" />
        <div>
          <h2 className="flex items-center gap-2 text-[14px] font-semibold text-foreground">
            <Disc className="size-4 text-primary" />
            Why image first?
          </h2>
          <p className="mt-1.5 max-w-3xl text-xs leading-relaxed text-muted-foreground">
            Failing drives can degrade further with every read. Once an image is created, scans can run against the
            image file instead of stressing the original hardware. If the source is disconnected or read errors occur
            mid-imaging, the engine records bad blocks or reports a structured error; no partial image is left under the
            final filename.
          </p>
        </div>
      </section>
    </div>
  );
}
