import { motion } from "framer-motion";
import {
  Activity,
  Disc,
  FileSearch,
  HardDrive,
  LayoutDashboard,
  LockKeyhole,
  Settings,
  ShieldCheck
} from "lucide-react";

import { LogoLockup } from "@/components/Logo";
import { Badge } from "@/components/ui/badge";
import { Separator } from "@/components/ui/separator";
import { Tooltip, TooltipContent, TooltipTrigger } from "@/components/ui/tooltip";
import { useAppInfo, useEngineStatus } from "@/lib/queries";
import { cn } from "@/lib/utils";
import { useAppStore, type AppView } from "@/stores/app-store";

interface NavItem {
  id: AppView;
  label: string;
  icon: typeof LayoutDashboard;
  hint: string;
}

const NAV_GROUPS: Array<{ label: string; items: NavItem[] }> = [
  {
    label: "Recovery",
    items: [
      { id: "overview", label: "Overview", icon: LayoutDashboard, hint: "Storage overview and safety status" },
      { id: "drives", label: "Drives", icon: HardDrive, hint: "Connected disks, volumes and partitions" },
      { id: "recovery", label: "Recovery", icon: FileSearch, hint: "Quick, deep and signature scanning" }
    ]
  },
  {
    label: "Tools",
    items: [
      { id: "imaging", label: "Disk Imaging", icon: Disc, hint: "Forensic read-only drive images" },
      { id: "smart", label: "SMART Health", icon: Activity, hint: "Drive health monitoring" }
    ]
  },
  {
    label: "System",
    items: [{ id: "settings", label: "Settings", icon: Settings, hint: "Engine, permissions and application info" }]
  }
];

export function Sidebar() {
  const activeView = useAppStore((state) => state.activeView);
  const setActiveView = useAppStore((state) => state.setActiveView);
  const engineStatus = useEngineStatus();
  const appInfo = useAppInfo();
  const status = engineStatus.data ?? appInfo.data?.engineStatus;
  const engineState = status?.state ?? "stopped";

  return (
    <aside className="relative z-20 flex h-full w-[252px] shrink-0 flex-col border-r border-border/80 bg-[#070c14]/80 backdrop-blur-xl">
      <div className="px-5 pt-5 pb-4">
        <LogoLockup />
      </div>

      <div className="flex-1 overflow-y-auto px-3 pb-4">
        <nav className="space-y-5" aria-label="Primary navigation">
          {NAV_GROUPS.map((group) => (
            <div key={group.label}>
              <p className="px-3 pb-2 text-[10px] font-semibold tracking-[0.18em] text-muted-foreground/70 uppercase">
                {group.label}
              </p>
              <div className="space-y-1">
                {group.items.map((item) => {
                  const Icon = item.icon;
                  const isActive = activeView === item.id;
                  return (
                    <Tooltip key={item.id}>
                      <TooltipTrigger asChild>
                        <button
                          type="button"
                          onClick={() => setActiveView(item.id)}
                          aria-current={isActive ? "page" : undefined}
                          className={cn(
                            "group relative flex w-full items-center gap-3 rounded-xl px-3 py-2.5 text-left text-[13px] font-medium transition-colors duration-200 outline-none focus-visible:ring-2 focus-visible:ring-ring",
                            isActive
                              ? "text-foreground"
                              : "text-muted-foreground hover:bg-white/[0.035] hover:text-secondary-foreground"
                          )}
                        >
                          {isActive && (
                            <motion.span
                              layoutId="sidebar-active"
                              transition={{ type: "spring", stiffness: 420, damping: 34 }}
                              className="absolute inset-0 rounded-xl border border-primary/20 bg-gradient-to-r from-primary/[0.14] via-primary/[0.05] to-transparent"
                            />
                          )}
                          {isActive && (
                            <span className="absolute top-1/2 left-0 h-5 w-[2px] -translate-y-1/2 rounded-full bg-primary shadow-[0_0_12px_rgba(63,227,255,0.9)]" />
                          )}
                          <Icon
                            className={cn(
                              "relative size-[17px] shrink-0 transition-colors",
                              isActive ? "text-primary" : "text-muted-foreground group-hover:text-secondary-foreground"
                            )}
                          />
                          <span className="relative">{item.label}</span>
                        </button>
                      </TooltipTrigger>
                      <TooltipContent side="right">{item.hint}</TooltipContent>
                    </Tooltip>
                  );
                })}
              </div>
            </div>
          ))}
        </nav>

        <div className="mt-6 rounded-xl border border-success/15 bg-gradient-to-br from-success/[0.08] to-transparent p-3.5">
          <div className="flex items-center gap-2">
            <div className="grid size-7 place-items-center rounded-lg border border-success/20 bg-success/10 text-success">
              <ShieldCheck className="size-3.5" />
            </div>
            <div>
              <p className="text-xs font-semibold text-foreground">Read-only guard</p>
              <p className="text-[10.5px] text-muted-foreground">Source writes blocked</p>
            </div>
          </div>
          <div className="mt-3 flex items-start gap-2 rounded-lg border border-white/[0.05] bg-black/20 px-2.5 py-2">
            <LockKeyhole className="mt-0.5 size-3 shrink-0 text-success" />
            <p className="text-[10.5px] leading-relaxed text-muted-foreground">
              Every source handle is opened for reading only. No repair, format or write operation exists in the engine.
            </p>
          </div>
        </div>
      </div>

      <Separator />
      <div className="p-3.5">
        <div className="rounded-xl border border-border bg-white/[0.025] p-3">
          <div className="flex items-center justify-between gap-2">
            <div className="flex items-center gap-2">
              <span
                className={cn(
                  "size-2 rounded-full",
                  engineState === "ready"
                    ? "bg-success shadow-[0_0_10px_rgba(52,226,162,0.9)]"
                    : engineState === "starting"
                      ? "animate-pulse bg-warning"
                      : engineState === "error"
                        ? "bg-destructive"
                        : "bg-muted-foreground/50"
                )}
              />
              <span className="text-[11px] font-medium text-secondary-foreground">
                {engineState === "ready"
                  ? "Native engine online"
                  : engineState === "starting"
                    ? "Starting engine…"
                    : engineState === "error"
                      ? "Engine unavailable"
                      : "Engine stopped"}
              </span>
            </div>
          </div>
          <div className="mt-2 flex items-center justify-between text-[10.5px] text-muted-foreground">
            <span>Local workspace</span>
            <Badge variant="outline" className="px-2 py-0 text-[10px]">
              v{appInfo.data?.version ?? "0.1.0"}
            </Badge>
          </div>
        </div>
      </div>
    </aside>
  );
}
