import { useMemo } from "react";
import { Filter, HardDrive, RefreshCw, Search, ShieldAlert, X } from "lucide-react";

import { DeviceCard } from "@/components/dashboard/DeviceCard";
import { EmptyState } from "@/components/dashboard/EmptyState";
import { EngineErrorCard } from "@/components/dashboard/EngineErrorCard";
import { PermissionNotice } from "@/components/dashboard/PermissionNotice";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { formatBytes, formatCount } from "@/lib/format";
import { useDevices, useEngineStatus } from "@/lib/queries";
import { cn } from "@/lib/utils";
import { useAppStore } from "@/stores/app-store";
import type { Device } from "@shared/contracts";

const FILTERS = [
  { id: "all", label: "All" },
  { id: "removable", label: "Removable" },
  { id: "internal", label: "Internal" },
  { id: "system", label: "System disk" }
] as const;

function matchesFilter(device: Device, filter: (typeof FILTERS)[number]["id"]): boolean {
  if (filter === "removable") return device.removable;
  if (filter === "internal") return !device.removable;
  if (filter === "system") return device.systemDisk;
  return true;
}

export function DrivesPage() {
  const devicesQuery = useDevices();
  const engineStatus = useEngineStatus();
  const driveFilter = useAppStore((state) => state.driveFilter);
  const setDriveFilter = useAppStore((state) => state.setDriveFilter);
  const driveSearch = useAppStore((state) => state.driveSearch);
  const setDriveSearch = useAppStore((state) => state.setDriveSearch);
  const setSelectedDeviceId = useAppStore((state) => state.setSelectedDeviceId);

  const info = engineStatus.data?.info ?? null;
  const allDevices = devicesQuery.data?.devices ?? [];

  const filteredDevices = useMemo(() => {
    const query = driveSearch.trim().toLowerCase();
    return allDevices.filter((device) => {
      if (!matchesFilter(device, driveFilter)) return false;
      if (!query) return true;
      const haystack = [
        device.name,
        device.path,
        device.id,
        device.vendor ?? "",
        device.model ?? "",
        device.serial ?? "",
        device.bus,
        ...device.partitions.flatMap((partition) => [
          partition.name,
          partition.path,
          partition.filesystem?.type ?? "",
          partition.filesystem?.label ?? ""
        ])
      ]
        .join(" ")
        .toLowerCase();
      return haystack.includes(query);
    });
  }, [allDevices, driveFilter, driveSearch]);

  const totalBytes = filteredDevices.reduce((total, device) => total + device.sizeBytes, 0);
  const loading = devicesQuery.isPending;
  const error = devicesQuery.isError ? devicesQuery.error : null;
  const errorPayload =
    error && typeof error === "object" && "payload" in error
      ? (error as { payload: { code: string; message: string; recoverable?: boolean } }).payload
      : error
        ? { code: "ENGINE_ERROR", message: error instanceof Error ? error.message : "Could not list devices", recoverable: true }
        : null;

  return (
    <div className="space-y-5">
      {info && <PermissionNotice info={info} />}

      {errorPayload && (
        <EngineErrorCard
          error={errorPayload}
          onRetry={() => void devicesQuery.refetch()}
          retrying={devicesQuery.isFetching}
        />
      )}

      {allDevices.some((device) => device.systemDisk) && (
        <div className="glass-subtle flex items-start gap-3 rounded-2xl border-warning/20 px-4 py-3.5">
          <ShieldAlert className="mt-0.5 size-4 shrink-0 text-warning" />
          <p className="text-xs leading-relaxed text-muted-foreground">
            <span className="font-medium text-secondary-foreground">System disk detected.</span> Devices hosting the
            running operating system are marked with a System disk badge. RecoverX never modifies any source device, and
            recovery or image destinations on the system or source disk are rejected by the native safety validator.
          </p>
        </div>
      )}

      <div className="glass-subtle flex flex-col gap-3 rounded-2xl p-4 lg:flex-row lg:items-center lg:justify-between">
        <div className="flex flex-1 flex-col gap-3 sm:flex-row sm:items-center">
          <div className="relative max-w-md flex-1">
            <Search className="pointer-events-none absolute top-1/2 left-3 size-3.5 -translate-y-1/2 text-muted-foreground" />
            <input
              type="search"
              value={driveSearch}
              onChange={(event) => setDriveSearch(event.target.value)}
              placeholder="Search model, serial, filesystem, path…"
              aria-label="Search devices"
              className="h-9 w-full rounded-lg border border-input bg-black/25 pr-8 pl-9 text-[12.5px] text-foreground placeholder:text-muted-foreground/70 focus:border-primary/50 focus:ring-2 focus:ring-primary/20 focus:outline-none"
            />
            {driveSearch && (
              <button
                type="button"
                onClick={() => setDriveSearch("")}
                aria-label="Clear search"
                className="absolute top-1/2 right-2.5 grid size-5 -translate-y-1/2 place-items-center rounded-md text-muted-foreground hover:bg-white/5 hover:text-foreground"
              >
                <X className="size-3" />
              </button>
            )}
          </div>

          <div className="flex flex-wrap items-center gap-1.5" role="group" aria-label="Filter devices">
            <Filter className="mr-1 size-3.5 text-muted-foreground" />
            {FILTERS.map((filter) => {
              const active = driveFilter === filter.id;
              return (
                <button
                  key={filter.id}
                  type="button"
                  onClick={() => setDriveFilter(filter.id)}
                  aria-pressed={active}
                  className={cn(
                    "rounded-lg border px-3 py-1.5 text-[11.5px] font-medium transition-colors focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none",
                    active
                      ? "border-primary/35 bg-primary/12 text-primary"
                      : "border-border bg-white/[0.02] text-muted-foreground hover:border-white/15 hover:text-secondary-foreground"
                  )}
                >
                  {filter.label}
                </button>
              );
            })}
          </div>
        </div>

        <div className="flex shrink-0 items-center gap-3">
          <div className="hidden text-right sm:block">
            <p className="text-[11px] font-medium text-secondary-foreground">
              {formatCount(filteredDevices.length, "device")} · {formatBytes(totalBytes)}
            </p>
            <p className="text-[10px] text-muted-foreground">
              {allDevices.length === filteredDevices.length ? "All discovered storage" : `Filtered from ${allDevices.length}`}
            </p>
          </div>
          <Button
            variant="secondary"
            size="sm"
            onClick={() => void devicesQuery.refetch()}
            disabled={devicesQuery.isFetching}
          >
            <RefreshCw className={cn("size-3.5", devicesQuery.isFetching && "animate-spin")} />
            Refresh
          </Button>
        </div>
      </div>

      {loading ? (
        <div className="grid gap-4 xl:grid-cols-2">
          {[0, 1, 2, 3].map((key) => (
            <div key={key} className="glass-panel rounded-2xl p-5">
              <div className="flex justify-between">
                <div className="flex gap-3">
                  <Skeleton className="size-11" />
                  <div className="space-y-2">
                    <Skeleton className="h-4 w-44" />
                    <Skeleton className="h-3 w-32" />
                  </div>
                </div>
                <Skeleton className="h-6 w-20" />
              </div>
              <Skeleton className="mt-5 h-2 w-full" />
              <Skeleton className="mt-4 h-14 w-full" />
            </div>
          ))}
        </div>
      ) : filteredDevices.length === 0 ? (
        <EmptyState
          title={allDevices.length === 0 ? "No storage devices detected" : "No devices match these filters"}
          description={
            allDevices.length === 0
              ? "Connect a drive and refresh. If a drive is connected but still missing, check driver and permission requirements."
              : "Try a different filter or clear the search query to see all discovered storage."
          }
          onRefresh={
            allDevices.length === 0
              ? () => void devicesQuery.refetch()
              : () => {
                  setDriveFilter("all");
                  setDriveSearch("");
                }
          }
          refreshing={devicesQuery.isFetching}
        />
      ) : (
        <>
          <div className="flex items-center gap-2 text-[11px] text-muted-foreground">
            <HardDrive className="size-3.5" />
            Showing {filteredDevices.length} of {allDevices.length} discovered devices
            {devicesQuery.data?.platform && (
              <Badge variant="outline" className="ml-1 text-[10px] uppercase">
                {devicesQuery.data.platform}
              </Badge>
            )}
          </div>
          <div className="grid gap-4 xl:grid-cols-2">
            {filteredDevices.map((device, index) => (
              <DeviceCard key={device.id} device={device} index={index} onInspect={setSelectedDeviceId} />
            ))}
          </div>
        </>
      )}
    </div>
  );
}
