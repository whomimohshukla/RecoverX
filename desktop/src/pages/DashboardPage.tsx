import { useState } from "react";
import { ArrowRight, BookOpen, FileSearch, Gauge, HardDrive, LockKeyhole, ShieldCheck, Sparkles } from "lucide-react";

import { DeviceCard } from "@/components/dashboard/DeviceCard";
import { EmptyState } from "@/components/dashboard/EmptyState";
import { EngineErrorCard } from "@/components/dashboard/EngineErrorCard";
import { Hero } from "@/components/dashboard/Hero";
import { PermissionNotice } from "@/components/dashboard/PermissionNotice";
import { RecoveryGuideDialog } from "@/components/dashboard/RecoveryGuideDialog";
import { SafetyBanner } from "@/components/dashboard/SafetyBanner";
import { StatsRow } from "@/components/dashboard/StatsRow";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Skeleton } from "@/components/ui/skeleton";
import { useAppInfo, useDevices, useEngineStatus } from "@/lib/queries";
import { useAppStore } from "@/stores/app-store";

const PIPELINE_STAGES = [
  {
    title: "Quick scan",
    state: "Available",
    icon: Gauge,
    description: "FAT/exFAT/NTFS/ext2-4 metadata scanning with deleted-entry enumeration and live progress.",
    tone: "success" as const
  },
  {
    title: "Deep & signature scan",
    state: "Available",
    icon: FileSearch,
    description: "Metadata scan plus validated carving of common file signatures from raw or damaged regions.",
    tone: "success" as const
  },
  {
    title: "Verified export",
    state: "Available",
    icon: LockKeyhole,
    description: "Destination safety checks, temporary writes, SHA-256 verification and per-file recovery reports.",
    tone: "success" as const
  }
];

export function DashboardPage() {
  const [guideOpen, setGuideOpen] = useState(false);
  const setActiveView = useAppStore((state) => state.setActiveView);
  const setSelectedDeviceId = useAppStore((state) => state.setSelectedDeviceId);

  const engineStatus = useEngineStatus();
  const appInfo = useAppInfo();
  const devicesQuery = useDevices();

  const status = engineStatus.data ?? appInfo.data?.engineStatus;
  const engineError = engineStatus.data?.error ?? appInfo.data?.engineStatus.error ?? null;
  const engineState = status?.state ?? "starting";
  const info = engineStatus.data?.info ?? appInfo.data?.engineStatus.info ?? null;
  const devices = devicesQuery.data?.devices ?? [];
  const loading = engineState === "starting" || devicesQuery.isPending || devicesQuery.isFetching;
  const fatalEngineError = engineState === "error" ? engineError ?? status?.error : null;
  const devicesError = devicesQuery.isError ? devicesQuery.error : null;
  const bridgeError = appInfo.isError && engineStatus.isError ? appInfo.error : null;

  const visibleDevices = devices.slice(0, 6);

  return (
    <div className="space-y-5">
      {fatalEngineError && (
        <EngineErrorCard
          error={fatalEngineError}
          onRetry={() => void engineStatus.refetch()}
          retrying={engineStatus.isFetching}
        />
      )}

      {!fatalEngineError && bridgeError && (
        <EngineErrorCard error={bridgeError instanceof Error && "payload" in bridgeError ? (bridgeError as { payload: Parameters<typeof EngineErrorCard>[0]["error"] }).payload : { code: "BRIDGE_UNAVAILABLE", message: bridgeError instanceof Error ? bridgeError.message : "Desktop bridge unavailable", recoverable: false }} />
      )}

      {!fatalEngineError && !bridgeError && devicesError && (
        <EngineErrorCard
          error={
            devicesError instanceof Error && "payload" in devicesError
              ? (devicesError as { payload: { code: string; message: string; recoverable?: boolean } }).payload
              : { code: "ENGINE_ERROR", message: devicesError instanceof Error ? devicesError.message : "Could not list devices", recoverable: true }
          }
          onRetry={() => void devicesQuery.refetch()}
          retrying={devicesQuery.isFetching}
        />
      )}

      <Hero
        devices={devices}
        info={info}
        loading={loading && devices.length === 0}
        onInspectDrives={() => setActiveView("drives")}
        onOpenGuide={() => setGuideOpen(true)}
      />

      {info && <PermissionNotice info={info} />}

      <StatsRow devices={devices} loading={loading && devices.length === 0} />

      <SafetyBanner />

      <section>
        <div className="mb-3 flex flex-wrap items-end justify-between gap-3">
          <div>
            <div className="flex items-center gap-2">
              <h2 className="text-[17px] font-semibold tracking-tight text-foreground">Connected storage</h2>
              <Badge variant="outline" className="text-[10px]">
                Live from native engine
              </Badge>
            </div>
            <p className="mt-1 text-xs text-muted-foreground">
              Disks, volumes and partitions enumerated through the operating system. Select a device for full details.
            </p>
          </div>
          {devices.length > 6 && (
            <Button variant="ghost" size="sm" onClick={() => setActiveView("drives")}>
              View all {devices.length} devices
              <ArrowRight className="size-3.5" />
            </Button>
          )}
        </div>

        {loading && devices.length === 0 ? (
          <div className="grid gap-4 xl:grid-cols-2">
            {[0, 1].map((key) => (
              <div key={key} className="glass-panel rounded-2xl p-5">
                <div className="flex justify-between">
                  <div className="flex gap-3">
                    <Skeleton className="size-11" />
                    <div className="space-y-2">
                      <Skeleton className="h-4 w-40" />
                      <Skeleton className="h-3 w-28" />
                    </div>
                  </div>
                  <Skeleton className="h-6 w-20" />
                </div>
                <Skeleton className="mt-5 h-2 w-full" />
                <Skeleton className="mt-4 h-12 w-full" />
              </div>
            ))}
          </div>
        ) : devices.length === 0 ? (
          <EmptyState
            title={fatalEngineError ? "Devices unavailable" : "No storage devices detected"}
            description={
              fatalEngineError
                ? "Resolve the native engine issue above, then refresh to enumerate connected storage."
                : "The operating system did not report any physical disks or volumes. Connect a drive and refresh, or check that the needed device drivers are present."
            }
            onRefresh={() => void devicesQuery.refetch()}
            refreshing={devicesQuery.isFetching}
          />
        ) : (
          <div className="grid gap-4 xl:grid-cols-2">
            {visibleDevices.map((device, index) => (
              <DeviceCard key={device.id} device={device} index={index} onInspect={setSelectedDeviceId} />
            ))}
          </div>
        )}
      </section>

      <section>
        <div className="mb-3">
          <div className="flex items-center gap-2">
            <h2 className="text-[17px] font-semibold tracking-tight text-foreground">Recovery pipeline</h2>
            <Badge variant="accent" className="text-[10px]">
              Roadmap
            </Badge>
          </div>
          <p className="mt-1 text-xs text-muted-foreground">
            Every stage runs in the native Rust engine over read-only source handles. Nothing below is simulated; each
            capability is reported by the engine at startup and unavailable features are disabled in the UI.
          </p>
        </div>
        <div className="grid gap-3 md:grid-cols-3">
          {PIPELINE_STAGES.map(({ title, state, icon: Icon, description, tone }) => (
            <div key={title} className="glass-subtle rounded-2xl p-4">
              <div className="flex items-start justify-between gap-3">
                <div className="grid size-9 place-items-center rounded-xl border border-border bg-white/[0.03] text-primary">
                  <Icon className="size-4" />
                </div>
                <Badge variant={tone === "success" ? "success" : tone === "accent" ? "accent" : "outline"} className="text-[10px]">
                  {state}
                </Badge>
              </div>
              <h3 className="mt-3 text-[13.5px] font-semibold text-foreground">{title}</h3>
              <p className="mt-1.5 text-xs leading-relaxed text-muted-foreground">{description}</p>
            </div>
          ))}
        </div>
      </section>

      <section className="glass-panel flex flex-col gap-4 rounded-2xl p-5 sm:flex-row sm:items-center sm:justify-between">
        <div className="flex items-start gap-3.5">
          <div className="grid size-10 shrink-0 place-items-center rounded-xl border border-accent/25 bg-accent/10 text-accent">
            <Sparkles className="size-5" />
          </div>
          <div>
            <h3 className="text-[14px] font-semibold text-foreground">Start with a safe drive inspection</h3>
            <p className="mt-1 max-w-2xl text-xs leading-relaxed text-muted-foreground">
              Review every partition and access state before scanning. If a drive is failing, image it first from Disk
              Imaging and scan the image instead — and avoid writing anything to the source in the meantime.
            </p>
          </div>
        </div>
        <div className="flex shrink-0 flex-wrap gap-2">
          <Button variant="secondary" onClick={() => setActiveView("drives")}>
            <HardDrive className="size-4" />
            Browse drives
          </Button>
          <Button variant="outline" onClick={() => setGuideOpen(true)}>
            <BookOpen className="size-4" />
            Safety guide
          </Button>
          <Button variant="ghost" onClick={() => setActiveView("settings")}>
            <ShieldCheck className="size-4" />
            Environment
          </Button>
        </div>
      </section>

      <RecoveryGuideDialog open={guideOpen} onOpenChange={setGuideOpen} />
    </div>
  );
}
