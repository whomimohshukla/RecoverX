import { motion } from "framer-motion";
import {
  ChevronRight,
  CircleSlash,
  HardDrive,
  LockKeyhole,
  ShieldCheck,
  Usb,
  TriangleAlert
} from "lucide-react";

import type { AccessState, Device, PartitionInfo } from "@shared/contracts";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { formatBytes, formatMountPoint } from "@/lib/format";
import { cn } from "@/lib/utils";

const PARTITION_ACCENTS = [
  "from-[#42e4ff] to-[#2b9fe6]",
  "from-[#8f7dff] to-[#5b6bff]",
  "from-[#34e2a2] to-[#159a87]",
  "from-[#ffb454] to-[#e07a3c]",
  "from-[#f47cc3] to-[#b258d6]",
  "from-[#7fa9ff] to-[#4f6ae0]"
];

export function AccessBadge({ access, compact = false }: { access: AccessState; compact?: boolean }) {
  const variant = access.readable
    ? "success"
    : access.requiresElevation
      ? "warning"
      : "muted";
  const label = access.readable ? "Readable" : access.requiresElevation ? "Elevated access" : "Unavailable";
  const Icon = access.readable ? ShieldCheck : access.requiresElevation ? LockKeyhole : CircleSlash;
  return (
    <Tooltip>
      <TooltipTrigger asChild>
        <Badge variant={variant} className={cn("cursor-default", compact && "gap-1 px-1.5 py-0 text-[10px]")}>
          <Icon className="size-3" />
          {!compact && label}
        </Badge>
      </TooltipTrigger>
      <TooltipContent side="top" className="max-w-[260px]">
        {access.message}
      </TooltipContent>
    </Tooltip>
  );
}

function PartitionBar({ device }: { device: Device }) {
  if (device.sizeBytes <= 0) {
    return (
      <div className="flex h-2 w-full items-center overflow-hidden rounded-full border border-dashed border-border bg-white/[0.02]">
        <span className="sr-only">No media size reported</span>
      </div>
    );
  }
  if (device.partitions.length === 0) {
    return (
      <div className="h-2 w-full overflow-hidden rounded-full bg-white/[0.05]">
        <div className="h-full w-full rounded-full bg-gradient-to-r from-primary/70 via-primary/40 to-accent/50" />
      </div>
    );
  }
  return (
    <div className="flex h-2 w-full gap-[2px] overflow-hidden rounded-full bg-white/[0.04]">
      {device.partitions.map((partition, index) => {
        const percent = Math.max(1.2, Math.min(100, (partition.sizeBytes / device.sizeBytes) * 100));
        const label = `${partition.name} · ${formatBytes(partition.sizeBytes)}${
          partition.filesystem ? ` · ${partition.filesystem.type}` : ""
        }`;
        return (
          <div
            key={partition.id}
            title={label}
            className={cn(
              "h-full rounded-[2px] bg-gradient-to-r transition-opacity hover:opacity-85",
              PARTITION_ACCENTS[index % PARTITION_ACCENTS.length]
            )}
            style={{ width: `${percent}%` }}
          />
        );
      })}
    </div>
  );
}

function PartitionRow({ partition }: { partition: PartitionInfo }) {
  const fsLabel = partition.filesystem?.type ?? "raw";
  const mount = partition.mountPoints.length > 0 ? partition.mountPoints.map(formatMountPoint).join(", ") : null;
  return (
    <div className="flex items-center gap-3 rounded-lg border border-white/[0.04] bg-black/20 px-3 py-2">
      <div className="grid size-7 shrink-0 place-items-center rounded-md border border-border bg-white/[0.03] text-[9px] font-semibold tracking-wide text-muted-foreground uppercase">
        {fsLabel.slice(0, 4)}
      </div>
      <div className="min-w-0 flex-1">
        <div className="flex items-center gap-2">
          <span className="truncate font-mono text-[11.5px] text-secondary-foreground">{partition.name}</span>
          {mount && (
            <span className="truncate text-[10.5px] text-muted-foreground" title={partition.mountPoints.join(", ")}>
              {mount}
            </span>
          )}
        </div>
        <div className="mt-0.5 flex items-center gap-2 text-[10px] text-muted-foreground">
          <span className="uppercase">{partition.filesystem?.type ?? "no filesystem metadata"}</span>
          {partition.filesystem?.label && <span className="truncate">· {partition.filesystem.label}</span>}
          {partition.readOnly && <span className="text-primary">· read-only flag</span>}
        </div>
      </div>
      <span className="shrink-0 font-mono text-[11px] text-secondary-foreground tabular-nums">
        {formatBytes(partition.sizeBytes)}
      </span>
      <AccessBadge access={partition.access} compact />
    </div>
  );
}

interface DeviceCardProps {
  device: Device;
  onInspect: (id: string) => void;
  index?: number;
}

export function DeviceCard({ device, onInspect, index = 0 }: DeviceCardProps) {
  const title = device.model?.trim() || device.name;
  const removableImpliesUsb = device.removable || device.bus === "usb";
  const sortedPartitions = [...device.partitions].sort(
    (a, b) => (a.offsetBytes ?? 0) - (b.offsetBytes ?? 0)
  );
  const visiblePartitions = sortedPartitions.slice(0, 4);
  const hiddenCount = sortedPartitions.length - visiblePartitions.length;
  const partitionBytes = sortedPartitions.reduce((total, partition) => total + partition.sizeBytes, 0);
  const unallocated = Math.max(0, device.sizeBytes - partitionBytes);

  return (
    <motion.article
      initial={{ opacity: 0, y: 12 }}
      animate={{ opacity: 1, y: 0 }}
      transition={{ duration: 0.35, delay: Math.min(index, 5) * 0.045, ease: [0.16, 1, 0.3, 1] }}
      className={cn(
        "glass-panel group relative flex flex-col overflow-hidden rounded-2xl p-5 transition-colors duration-300 hover:border-primary/20",
        device.systemDisk && "border-warning/15"
      )}
    >
      <div className="pointer-events-none absolute inset-x-0 top-0 h-px bg-gradient-to-r from-transparent via-primary/30 to-transparent opacity-0 transition-opacity duration-300 group-hover:opacity-100" />
      <div className="flex items-start justify-between gap-4">
        <div className="flex min-w-0 gap-3.5">
          <div
            className={cn(
              "grid size-11 shrink-0 place-items-center rounded-xl border shadow-inner",
              removableImpliesUsb
                ? "border-accent/25 bg-accent/10 text-[#b8acff]"
                : "border-primary/20 bg-primary/[0.08] text-primary"
            )}
          >
            {removableImpliesUsb ? <Usb className="size-5" /> : <HardDrive className="size-5" />}
          </div>
          <div className="min-w-0">
            <h3 className="truncate text-[15px] font-semibold tracking-tight text-foreground" title={title}>
              {title}
            </h3>
            <p className="mt-0.5 truncate font-mono text-[10.5px] text-muted-foreground" title={device.path}>
              {device.path}
            </p>
          </div>
        </div>
        <div className="shrink-0 text-right">
          <p className="text-lg font-semibold tracking-tight text-foreground tabular-nums">
            {formatBytes(device.sizeBytes)}
          </p>
          <p className="mt-0.5 text-[10px] tracking-wide text-muted-foreground uppercase">
            {device.kind === "disk" ? "Physical disk" : "Volume"}
          </p>
        </div>
      </div>

      <div className="mt-4 flex flex-wrap items-center gap-1.5">
        <Badge variant="secondary" className="font-mono text-[10px] uppercase">
          {device.bus}
        </Badge>
        {device.removable && (
          <Badge variant="accent" className="text-[10px]">
            Removable
          </Badge>
        )}
        {device.systemDisk && (
          <Tooltip>
            <TooltipTrigger asChild>
              <Badge variant="warning" className="cursor-default text-[10px]">
                <TriangleAlert className="size-3" />
                System disk
              </Badge>
            </TooltipTrigger>
            <TooltipContent side="top" className="max-w-[270px]">
              This disk hosts the running operating system. RecoverX flags it to prevent accidental source/destination
              confusion; recovery destinations on this disk are rejected.
            </TooltipContent>
          </Tooltip>
        )}
        {device.readOnly && (
          <Badge variant="default" className="text-[10px]">
            Read-only
          </Badge>
        )}
        <AccessBadge access={device.access} />
      </div>

      <div className="mt-5">
        <div className="mb-2 flex items-center justify-between text-[10px] text-muted-foreground">
          <span className="tracking-wide uppercase">Partition layout</span>
          <span className="font-mono">{formatBytes(partitionBytes)} partitioned</span>
        </div>
        <PartitionBar device={device} />
        {device.partitions.length > 0 && unallocated > 0 && device.sizeBytes > 0 && (
          <p className="mt-1.5 text-[10px] text-muted-foreground/70">
            {formatBytes(unallocated)} not assigned to a reported partition
          </p>
        )}
      </div>

      <div className="mt-4 flex-1 space-y-1.5">
        {visiblePartitions.length > 0 ? (
          visiblePartitions.map((partition) => <PartitionRow key={partition.id} partition={partition} />)
        ) : (
          <div className="rounded-lg border border-dashed border-border px-3 py-2.5 text-[11px] text-muted-foreground">
            {device.filesystem
              ? `Filesystem: ${device.filesystem.type}${device.mountPoints.length ? ` · ${device.mountPoints.join(", ")}` : ""}`
              : "No partitions were reported by the operating system for this device."}
          </div>
        )}
        {hiddenCount > 0 && (
          <p className="px-1 text-[10.5px] text-muted-foreground">+ {hiddenCount} more partition(s) in device details</p>
        )}
      </div>

      <div className="mt-4 flex items-center justify-between gap-3 border-t border-border/70 pt-3.5">
        <span className="truncate text-[10.5px] text-muted-foreground">
          {device.vendor ? `${device.vendor} · ` : ""}
          {device.serial ? `SN ${device.serial}` : device.partitions.length > 0 ? `${device.partitions.length} partition${device.partitions.length === 1 ? "" : "s"}` : "No serial reported"}
        </span>
        <Button variant="secondary" size="sm" onClick={() => onInspect(device.id)} className="shrink-0">
          Inspect
          <ChevronRight className="size-3.5" />
        </Button>
      </div>
    </motion.article>
  );
}
