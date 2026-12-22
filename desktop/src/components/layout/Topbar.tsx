import { RefreshCw, ShieldAlert, ShieldCheck } from "lucide-react";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { useAppInfo, useDevices, useEngineStatus, useRefreshDevices } from "@/lib/queries";
import { cn } from "@/lib/utils";
import { useAppStore, type AppView } from "@/stores/app-store";

const VIEW_META: Record<AppView, { eyebrow: string; title: string; description: string }> = {
  overview: {
    eyebrow: "Workspace",
    title: "Overview",
    description: "Inspect connected storage and verify your read-only recovery environment"
  },
  drives: {
    eyebrow: "Workspace",
    title: "Drives",
    description: "Physical disks, volumes and partitions discovered by the native engine"
  },
  recovery: {
    eyebrow: "Recovery",
    title: "Recovery",
    description: "Scan devices, preview real bytes and export verified files"
  },
  imaging: {
    eyebrow: "Tools",
    title: "Disk Imaging",
    description: "Read-only imaging with verification and bad-block maps"
  },
  smart: {
    eyebrow: "Tools",
    title: "SMART Health",
    description: "Drive health monitoring without repair or self-test commands"
  },
  settings: {
    eyebrow: "System",
    title: "Settings",
    description: "Engine details, permission requirements and safety policy"
  }
};

export function Topbar() {
  const activeView = useAppStore((state) => state.activeView);
  const meta = VIEW_META[activeView];
  const engineStatus = useEngineStatus();
  const appInfo = useAppInfo();
  const refresh = useRefreshDevices();
  const devices = useDevices();
  const status = engineStatus.data ?? appInfo.data?.engineStatus;
  const engineState = status?.state ?? "stopped";
  const info = status?.info;

  const engineLabel =
    engineState === "ready"
      ? "Engine ready"
      : engineState === "starting"
        ? "Starting…"
        : engineState === "error"
          ? "Engine error"
          : "Engine stopped";

  return (
    <header className="relative z-10 flex h-[68px] shrink-0 items-center justify-between gap-4 border-b border-border/70 bg-background/35 px-6 backdrop-blur-xl xl:px-8">
      <div className="min-w-0">
        <div className="flex items-center gap-2 text-[10.5px] font-semibold tracking-[0.16em] text-muted-foreground uppercase">
          <span>{meta.eyebrow}</span>
          <span className="text-muted-foreground/40">/</span>
          <span className="text-primary/90">{meta.title}</span>
        </div>
        <p className="mt-1 truncate text-[12.5px] text-muted-foreground">{meta.description}</p>
      </div>

      <div className="flex shrink-0 items-center gap-2">
        {info && (
          <Tooltip>
            <TooltipTrigger asChild>
              <Badge
                variant={info.elevated ? "success" : "warning"}
                className="h-8 cursor-default gap-1.5 px-2.5 text-[10.5px]"
              >
                {info.elevated ? <ShieldCheck className="size-3.5" /> : <ShieldAlert className="size-3.5" />}
                {info.elevated ? "Elevated" : "Standard user"}
              </Badge>
            </TooltipTrigger>
            <TooltipContent side="bottom" className="max-w-[280px]">
              {info.elevated
                ? "The engine has the privileges needed to open raw devices read-only."
                : info.platform === "windows"
                  ? "Raw physical disks require Administrator privileges. Restart RecoverX as Administrator to scan drives."
                  : "Raw block devices usually require root privileges. Restart RecoverX with sudo or grant read access to your user."}
            </TooltipContent>
          </Tooltip>
        )}

        <Tooltip>
          <TooltipTrigger asChild>
            <div className="flex h-8 items-center gap-2 rounded-full border border-border bg-white/[0.025] px-3">
              <span
                className={cn(
                  "size-1.5 rounded-full",
                  engineState === "ready"
                    ? "bg-success shadow-[0_0_8px_rgba(52,226,162,0.9)]"
                    : engineState === "starting"
                      ? "animate-pulse bg-warning"
                      : engineState === "error"
                        ? "bg-destructive"
                        : "bg-muted-foreground/50"
                )}
              />
              <span className="text-[11px] font-medium text-secondary-foreground">{engineLabel}</span>
              {info && (
                <>
                  <span className="text-muted-foreground/40">·</span>
                  <span className="font-mono text-[10px] text-muted-foreground">v{info.version}</span>
                </>
              )}
            </div>
          </TooltipTrigger>
          <TooltipContent side="bottom" className="max-w-[300px]">
            {info
              ? `${info.name} ${info.version} · protocol ${info.protocolVersion} · ${info.platform}/${info.arch}`
              : "The desktop bridge is waiting for the native engine."}
          </TooltipContent>
        </Tooltip>

        <Button
          variant="secondary"
          size="icon"
          aria-label="Refresh connected devices"
          onClick={() => refresh.mutate()}
          disabled={refresh.isPending || devices.isFetching}
        >
          <RefreshCw className={cn("size-4", (refresh.isPending || devices.isFetching) && "animate-spin")} />
        </Button>
      </div>
    </header>
  );
}
