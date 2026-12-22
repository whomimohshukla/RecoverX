import { AlertTriangle, HardDrive, ShieldAlert } from "lucide-react";

import type { Device } from "@shared/contracts";
import { Badge } from "@/components/ui/badge";
import { formatBytes, formatCount } from "@/lib/format";

interface SourceSelectorProps {
  devices: Device[];
  deviceId: string;
  partitionId: string | null;
  onDeviceChange: (deviceId: string) => void;
  onPartitionChange: (partitionId: string | null) => void;
  disabled?: boolean;
}

const SELECT_CLASS =
  "h-9 w-full rounded-lg border border-input bg-black/25 px-3 text-[12.5px] text-foreground focus:border-primary/50 focus:ring-2 focus:ring-primary/20 focus:outline-none disabled:cursor-not-allowed disabled:opacity-60";

function deviceLabel(device: Device): string {
  const model = device.model?.trim() || device.vendor?.trim() || device.name;
  const flags = [device.systemDisk ? "system disk" : null, device.removable ? "removable" : null]
    .filter(Boolean)
    .join(", ");
  return `${model} — ${device.path} (${formatBytes(device.sizeBytes)})${flags ? ` [${flags}]` : ""}`;
}

export function SourceSelector({
  devices,
  deviceId,
  partitionId,
  onDeviceChange,
  onPartitionChange,
  disabled
}: SourceSelectorProps) {
  const device = devices.find((candidate) => candidate.id === deviceId) ?? null;
  const partition = device?.partitions.find((candidate) => candidate.id === partitionId) ?? null;
  const target = partition ?? device;
  const filesystem = partition?.filesystem ?? device?.filesystem ?? null;
  const mountPoints = partition ? partition.mountPoints : (device?.mountPoints ?? []);
  const access = partition?.access ?? device?.access ?? null;
  const targetSize = partition ? partition.sizeBytes : (device?.sizeBytes ?? 0);
  const targetPath = partition ? partition.path : (device?.path ?? "—");

  if (devices.length === 0) {
    return (
      <div className="rounded-xl border border-dashed border-border px-4 py-6 text-center text-xs text-muted-foreground">
        No devices are currently available. Connect a drive and refresh the device list.
      </div>
    );
  }

  return (
    <div className="space-y-4">
      <div className="grid gap-4 sm:grid-cols-2">
        <label className="block space-y-1.5">
          <span className="text-[11px] font-medium tracking-wide text-muted-foreground uppercase">
            Source device
          </span>
          <select
            aria-label="Source device"
            className={SELECT_CLASS}
            value={deviceId}
            disabled={disabled}
            onChange={(event) => onDeviceChange(event.target.value)}
          >
            {!device && <option value="">Select a device…</option>}
            {devices.map((candidate) => (
              <option key={candidate.id} value={candidate.id}>
                {deviceLabel(candidate)}
              </option>
            ))}
          </select>
        </label>

        <label className="block space-y-1.5">
          <span className="text-[11px] font-medium tracking-wide text-muted-foreground uppercase">
            Scan target
          </span>
          <select
            aria-label="Scan target"
            className={SELECT_CLASS}
            value={partitionId ?? ""}
            disabled={disabled || !device || device.partitions.length === 0}
            onChange={(event) => onPartitionChange(event.target.value || null)}
          >
            <option value="">
              Whole device ({formatBytes(device?.sizeBytes ?? 0)})
            </option>
            {(device?.partitions ?? []).map((candidate) => (
              <option key={candidate.id} value={candidate.id}>
                {candidate.name} — {formatBytes(candidate.sizeBytes)}
                {candidate.filesystem?.type ? ` (${candidate.filesystem.type})` : ""}
              </option>
            ))}
          </select>
        </label>
      </div>

      {device && target && (
        <div className="rounded-xl border border-border bg-black/20 p-4">
          <div className="flex flex-wrap items-start justify-between gap-3">
            <div className="min-w-0">
              <div className="flex flex-wrap items-center gap-2">
                <HardDrive className="size-3.5 text-primary" />
                <p className="truncate text-[13px] font-medium text-foreground">
                  {partition ? partition.name : device.model?.trim() || device.name}
                </p>
                <Badge variant="outline" className="text-[10px]">
                  {partition ? "Partition" : device.bus === "image" ? "Disk image" : device.kind === "disk" ? "Disk" : "Volume"}
                </Badge>
                {device.systemDisk && (
                  <Badge variant="warning" className="text-[10px]">
                    System disk
                  </Badge>
                )}
                {device.removable && (
                  <Badge variant="accent" className="text-[10px]">
                    Removable
                  </Badge>
                )}
              </div>
              <p className="mt-1 font-mono text-[11px] break-all text-muted-foreground">{targetPath}</p>
            </div>
            <Badge variant={access?.readable ? "success" : "warning"} className="text-[10px]">
              {access ? (access.readable ? "Readable" : "Requires elevation / access") : "Unknown access"}
            </Badge>
          </div>

          <div className="mt-3 grid gap-2 text-[11.5px] sm:grid-cols-3">
            <div>
              <span className="text-muted-foreground">Size: </span>
              <span className="font-mono text-secondary-foreground">{formatBytes(targetSize)}</span>
            </div>
            <div>
              <span className="text-muted-foreground">Filesystem: </span>
              <span className="text-secondary-foreground">
                {filesystem ? `${filesystem.type}${filesystem.label ? ` (${filesystem.label})` : ""}` : "Not reported"}
              </span>
            </div>
            <div>
              <span className="text-muted-foreground">Mount points: </span>
              <span className="break-all text-secondary-foreground">
                {mountPoints.length > 0 ? mountPoints.join(", ") : "None"}
              </span>
            </div>
          </div>

          {device.partitions.length > 0 && !partition && (
            <p className="mt-2 text-[11px] text-muted-foreground">
              Whole-device scans inspect {formatCount(device.partitions.length, "partition")} found by the OS. Select a
              partition above to target one filesystem directly.
            </p>
          )}

          {access && !access.readable && (
            <div className="mt-3 flex items-start gap-2 rounded-lg border border-warning/20 bg-warning/[0.05] px-3 py-2.5">
              <AlertTriangle className="mt-0.5 size-3.5 shrink-0 text-warning" />
              <p className="text-[11px] leading-relaxed text-muted-foreground">
                <span className="font-medium text-secondary-foreground">Read access is not available as this user.</span>{" "}
                {access.message}. Raw scans may fail with a permission error until RecoverX is launched with elevated
                privileges (or a udev rule grants read access). No write access is ever requested.
              </p>
            </div>
          )}

          {device.systemDisk && mountPoints.length > 0 && (
            <div className="mt-3 flex items-start gap-2 rounded-lg border border-warning/20 bg-warning/[0.05] px-3 py-2.5">
              <ShieldAlert className="mt-0.5 size-3.5 shrink-0 text-warning" />
              <p className="text-[11px] leading-relaxed text-muted-foreground">
                <span className="font-medium text-secondary-foreground">System disk warning.</span> Its mount points
                include the running operating system. The destination validator rejects any recovery or image output
                placed on this device; choose a different physical drive.
              </p>
            </div>
          )}

          {mountPoints.length > 0 && !device.systemDisk && (
            <p className="mt-2 text-[11px] leading-relaxed text-muted-foreground">
              Recovery or image output cannot be written inside a mounted source filesystem ({mountPoints.join(", ")}).
            </p>
          )}
        </div>
      )}
    </div>
  );
}
