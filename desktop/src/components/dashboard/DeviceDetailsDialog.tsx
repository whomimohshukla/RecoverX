import { useQuery } from "@tanstack/react-query";
import { Cpu, FileSearch, Fingerprint, HardDrive, Info, LockKeyhole, ShieldCheck } from "lucide-react";

import type { Device } from "@shared/contracts";
import { AccessBadge } from "@/components/dashboard/DeviceCard";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle
} from "@/components/ui/dialog";
import { Separator } from "@/components/ui/separator";
import { Skeleton } from "@/components/ui/skeleton";
import { formatBytes, formatMountPoint } from "@/lib/format";
import { queryKeys } from "@/lib/queries";
import { recoverxApi } from "@/lib/recoverx";
import { useAppStore } from "@/stores/app-store";

function DetailRow({ label, value, mono }: { label: string; value: string; mono?: boolean }) {
  return (
    <div className="flex items-start justify-between gap-4 py-2">
      <dt className="shrink-0 text-[11.5px] text-muted-foreground">{label}</dt>
      <dd
        className={`min-w-0 text-right text-[12px] break-words text-secondary-foreground ${
          mono ? "font-mono text-[11px]" : ""
        }`}
      >
        {value}
      </dd>
    </div>
  );
}

function DeviceDetailBody({ device }: { device: Device }) {
  const fs = device.filesystem;
  return (
    <div className="space-y-5">
      <div className="flex flex-wrap items-center gap-1.5">
        <Badge variant="secondary" className="font-mono text-[10px] uppercase">
          {device.bus}
        </Badge>
        <Badge variant="outline" className="text-[10px]">
          {device.kind === "disk" ? "Physical disk" : "Volume"}
        </Badge>
        {device.removable && (
          <Badge variant="accent" className="text-[10px]">
            Removable
          </Badge>
        )}
        {device.systemDisk && (
          <Badge variant="warning" className="text-[10px]">
            System disk
          </Badge>
        )}
        {device.readOnly && (
          <Badge variant="default" className="text-[10px]">
            Read-only
          </Badge>
        )}
        <AccessBadge access={device.access} />
      </div>

      <div className="rounded-xl border border-border bg-white/[0.025] p-4">
        <div className="flex items-start gap-3">
          <div className="grid size-9 shrink-0 place-items-center rounded-lg border border-border bg-white/[0.03] text-primary">
            <Info className="size-4" />
          </div>
          <div className="min-w-0 text-xs leading-relaxed text-muted-foreground">
            <p className="font-medium text-secondary-foreground">{device.access.message}</p>
            <p className="mt-1">
              Access state is probed by attempting a read-only open. The engine never requests write access, never
              locks the volume and never mounts or modifies anything.
            </p>
          </div>
        </div>
      </div>

      <div className="grid gap-5 lg:grid-cols-2">
        <section>
          <h4 className="mb-1 text-[10.5px] font-semibold tracking-[0.16em] text-muted-foreground uppercase">
            Identity
          </h4>
          <dl className="divide-y divide-border/60">
            <DetailRow label="Display name" value={device.name} />
            <DetailRow label="Device path" value={device.path} mono />
            <DetailRow label="Device ID" value={device.id} mono />
            <DetailRow label="Vendor" value={device.vendor ?? "Not reported"} />
            <DetailRow label="Model" value={device.model ?? "Not reported"} />
            <DetailRow label="Serial number" value={device.serial ?? "Not reported"} mono />
          </dl>
        </section>

        <section>
          <h4 className="mb-1 text-[10.5px] font-semibold tracking-[0.16em] text-muted-foreground uppercase">
            Geometry
          </h4>
          <dl className="divide-y divide-border/60">
            <DetailRow label="Capacity" value={formatBytes(device.sizeBytes)} />
            <DetailRow
              label="Logical sector"
              value={device.logicalSectorSize ? `${device.logicalSectorSize} bytes` : "Not reported"}
            />
            <DetailRow
              label="Physical sector"
              value={device.physicalSectorSize ? `${device.physicalSectorSize} bytes` : "Not reported"}
            />
            <DetailRow label="Partitions reported" value={String(device.partitions.length)} />
            <DetailRow
              label="Mount points"
              value={device.mountPoints.length ? device.mountPoints.map(formatMountPoint).join(", ") : "Not mounted"}
            />
            <DetailRow
              label="Filesystem"
              value={fs ? `${fs.type}${fs.label ? ` (${fs.label})` : ""}` : "No filesystem metadata"}
            />
          </dl>
        </section>
      </div>

      <Separator />

      <section>
        <div className="mb-2 flex items-center justify-between">
          <h4 className="text-[10.5px] font-semibold tracking-[0.16em] text-muted-foreground uppercase">
            Partitions &amp; volumes
          </h4>
          <span className="font-mono text-[10.5px] text-muted-foreground">
            {device.partitions.length} entr{device.partitions.length === 1 ? "y" : "ies"}
          </span>
        </div>
        {device.partitions.length === 0 ? (
          <p className="rounded-xl border border-dashed border-border px-4 py-5 text-center text-xs text-muted-foreground">
            The operating system did not report partitions for this device.
          </p>
        ) : (
          <div className="space-y-2">
            {device.partitions.map((partition) => (
              <div key={partition.id} className="rounded-xl border border-border bg-black/20 p-3.5">
                <div className="flex items-start justify-between gap-3">
                  <div className="min-w-0">
                    <div className="flex flex-wrap items-center gap-2">
                      <span className="text-[12.5px] font-medium text-foreground">{partition.name}</span>
                      <span className="font-mono text-[10px] text-muted-foreground">{partition.path}</span>
                    </div>
                    <div className="mt-1 flex flex-wrap items-center gap-x-2 gap-y-1 text-[10.5px] text-muted-foreground">
                      <span className="font-mono">{formatBytes(partition.sizeBytes)}</span>
                      {partition.offsetBytes !== null && (
                        <span>offset {formatBytes(partition.offsetBytes)}</span>
                      )}
                      {partition.number !== null && <span>#{partition.number}</span>}
                      {partition.filesystem && <span className="uppercase">{partition.filesystem.type}</span>}
                      {partition.filesystem?.label && <span>· {partition.filesystem.label}</span>}
                      {partition.readOnly && <span className="text-primary">· read-only flagged</span>}
                    </div>
                    {partition.filesystem && partition.filesystem.uuid && (
                      <p className="mt-1 font-mono text-[10px] text-muted-foreground/80">
                        UUID {partition.filesystem.uuid}
                      </p>
                    )}
                    {partition.mountPoints.length > 0 && (
                      <p className="mt-1 truncate text-[10.5px] text-muted-foreground">
                        Mounted at {partition.mountPoints.map(formatMountPoint).join(", ")}
                      </p>
                    )}
                  </div>
                  <AccessBadge access={partition.access} />
                </div>
              </div>
            ))}
          </div>
        )}
      </section>

      <div className="flex flex-wrap items-center gap-2 rounded-xl border border-warning/15 bg-warning/[0.05] px-3.5 py-3 text-[11px] leading-relaxed text-muted-foreground">
        <LockKeyhole className="size-3.5 shrink-0 text-warning" />
        <span>
          Device inspection above is real data from the native engine. Use Recovery to probe partitions, scan
          filesystems and preview files read-only.
        </span>
      </div>
    </div>
  );
}

export function DeviceDetailsDialog() {
  const selectedDeviceId = useAppStore((state) => state.selectedDeviceId);
  const setSelectedDeviceId = useAppStore((state) => state.setSelectedDeviceId);
  const open = selectedDeviceId !== null;

  const detailQuery = useQuery({
    queryKey: [...queryKeys.devices, "detail", selectedDeviceId] as const,
    queryFn: () => recoverxApi.getDevice(selectedDeviceId as string),
    enabled: open,
    retry: false
  });

  const device = detailQuery.data;

  return (
    <Dialog open={open} onOpenChange={(next) => !next && setSelectedDeviceId(null)}>
      <DialogContent className="w-[min(94vw,780px)]">
        <DialogHeader>
          <div className="flex items-center gap-2">
            <Badge variant="default" className="text-[10px]">
              <HardDrive className="size-3" />
              Native inspection
            </Badge>
            {device?.systemDisk && (
              <Badge variant="warning" className="text-[10px]">
                <Cpu className="size-3" />
                Hosts running OS
              </Badge>
            )}
            <Badge variant="success" className="text-[10px]">
              <ShieldCheck className="size-3" />
              Read-only
            </Badge>
          </div>
          <DialogTitle className="mt-1">
            {device ? device.model?.trim() || device.name : detailQuery.isError ? "Device unavailable" : "Loading device…"}
          </DialogTitle>
          <DialogDescription>
            Live metadata reported by the operating system through the RecoverX native engine.
          </DialogDescription>
        </DialogHeader>

        {detailQuery.isPending && (
          <div className="space-y-4">
            <Skeleton className="h-20 w-full" />
            <div className="grid gap-4 lg:grid-cols-2">
              <Skeleton className="h-44 w-full" />
              <Skeleton className="h-44 w-full" />
            </div>
            <Skeleton className="h-28 w-full" />
          </div>
        )}

        {detailQuery.isError && (
          <div className="rounded-xl border border-destructive/25 bg-destructive/[0.06] p-4 text-sm text-muted-foreground">
            <div className="flex items-start gap-3">
              <Fingerprint className="mt-0.5 size-4 shrink-0 text-destructive" />
              <div>
                <p className="font-medium text-foreground">Could not load this device</p>
                <p className="mt-1 text-xs leading-relaxed">
                  {detailQuery.error instanceof Error
                    ? detailQuery.error.message
                    : "The native engine did not return device details."}
                </p>
                <Button
                  variant="secondary"
                  size="sm"
                  className="mt-3"
                  onClick={() => void detailQuery.refetch()}
                >
                  <FileSearch className="size-3.5" />
                  Try again
                </Button>
              </div>
            </div>
          </div>
        )}

        {device && <DeviceDetailBody device={device} />}
      </DialogContent>
    </Dialog>
  );
}
