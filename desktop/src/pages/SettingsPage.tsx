import { Check, Copy, Cpu, FileCode2, HardDrive, RefreshCw, ShieldCheck, Terminal, X } from "lucide-react";
import { useState } from "react";

import { EngineErrorCard } from "@/components/dashboard/EngineErrorCard";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Separator } from "@/components/ui/separator";
import { useAppInfo, useEngineStatus, useRestartEngine } from "@/lib/queries";
import { cn } from "@/lib/utils";
import { useAppStore } from "@/stores/app-store";

const CAPABILITY_LABELS: Array<{
  key: keyof NonNullable<NonNullable<Awaited<ReturnType<typeof useEngineStatus>["data"]>>["info"]>["capabilities"];
  label: string;
}> = [
  { key: "deviceDiscovery", label: "Device discovery" },
  { key: "readOnlyBlockAccess", label: "Read-only block access" },
  { key: "filesystemMetadata", label: "Filesystem metadata" },
  { key: "quickScan", label: "Quick scan" },
  { key: "deepScan", label: "Deep scan" },
  { key: "signatureScan", label: "Signature scan" },
  { key: "recoveryExport", label: "Recovery export" },
  { key: "diskImaging", label: "Disk imaging" },
  { key: "smartMonitor", label: "SMART monitor" }
];

function InfoRow({ label, value, mono }: { label: string; value: string; mono?: boolean }) {
  return (
    <div className="flex items-start justify-between gap-4 py-2.5">
      <span className="text-xs text-muted-foreground">{label}</span>
      <span className={cn("min-w-0 text-right text-xs break-all text-secondary-foreground", mono && "font-mono text-[11px]")}>
        {value}
      </span>
    </div>
  );
}

export function SettingsPage() {
  const appInfo = useAppInfo();
  const engineStatus = useEngineStatus();
  const restart = useRestartEngine();
  const setActiveView = useAppStore((state) => state.setActiveView);
  const [copied, setCopied] = useState(false);

  const info = engineStatus.data?.info ?? appInfo.data?.engineStatus.info ?? null;
  const status = engineStatus.data ?? appInfo.data?.engineStatus;
  const error = status?.error ?? null;
  const enginePath = status?.enginePath ?? null;

  const copyPath = async () => {
    if (!enginePath) return;
    try {
      await navigator.clipboard.writeText(enginePath);
      setCopied(true);
      setTimeout(() => setCopied(false), 1500);
    } catch {
      setCopied(false);
    }
  };

  return (
    <div className="space-y-5">
      {error && (
        <EngineErrorCard
          error={error}
          onRetry={() => void engineStatus.refetch()}
          retrying={engineStatus.isFetching}
        />
      )}

      <div className="grid gap-4 xl:grid-cols-2">
        <section className="glass-panel rounded-2xl p-5">
          <div className="flex items-center justify-between">
            <div className="flex items-center gap-2.5">
              <div className="grid size-9 place-items-center rounded-xl border border-primary/20 bg-primary/10 text-primary">
                <Cpu className="size-4" />
              </div>
              <div>
                <h2 className="text-[14.5px] font-semibold text-foreground">Native engine</h2>
                <p className="text-[11px] text-muted-foreground">Rust process connected over validated NDJSON</p>
              </div>
            </div>
            <Button
              variant="secondary"
              size="sm"
              onClick={() => restart.mutate()}
              disabled={restart.isPending}
            >
              <RefreshCw className={cn("size-3.5", restart.isPending && "animate-spin")} />
              Restart
            </Button>
          </div>

          <Separator className="my-4" />

          <div className="divide-y divide-border/60">
            <InfoRow label="State" value={status?.state ?? "starting"} mono />
            <InfoRow label="Binary" value={info ? `${info.name} ${info.version}` : "Unavailable"} />
            <InfoRow label="Protocol version" value={info ? String(info.protocolVersion) : "Unavailable"} mono />
            <InfoRow label="Platform" value={info ? `${info.platform} / ${info.arch}` : "Unavailable"} mono />
            <InfoRow label="Privilege" value={info ? (info.elevated ? "Elevated (Administrator / root)" : "Standard user") : "Unavailable"} />
            <div className="flex items-start justify-between gap-4 py-2.5">
              <span className="shrink-0 text-xs text-muted-foreground">Engine path</span>
              <div className="flex min-w-0 items-center gap-2">
                <span className="min-w-0 text-right font-mono text-[11px] break-all text-secondary-foreground">
                  {enginePath ?? "Not resolved"}
                </span>
                {enginePath && (
                  <button
                    type="button"
                    onClick={() => void copyPath()}
                    aria-label="Copy engine path"
                    className="grid size-7 shrink-0 place-items-center rounded-md border border-border text-muted-foreground transition-colors hover:bg-white/5 hover:text-foreground"
                  >
                    {copied ? <Check className="size-3.5 text-success" /> : <Copy className="size-3.5" />}
                  </button>
                )}
              </div>
            </div>
          </div>
        </section>

        <section className="glass-panel rounded-2xl p-5">
          <div className="flex items-center gap-2.5">
            <div className="grid size-9 place-items-center rounded-xl border border-success/20 bg-success/10 text-success">
              <ShieldCheck className="size-4" />
            </div>
            <div>
              <h2 className="text-[14.5px] font-semibold text-foreground">Engine capabilities</h2>
              <p className="text-[11px] text-muted-foreground">Reported honestly by the native engine at startup</p>
            </div>
          </div>
          <Separator className="my-4" />
          <div className="grid gap-2 sm:grid-cols-2">
            {CAPABILITY_LABELS.map(({ key, label }) => {
              const enabled = Boolean(info?.capabilities[key]);
              return (
                <div
                  key={key}
                  className={cn(
                    "flex items-center justify-between rounded-lg border px-3 py-2.5 text-xs",
                    enabled ? "border-success/20 bg-success/[0.05] text-secondary-foreground" : "border-border bg-white/[0.02] text-muted-foreground"
                  )}
                >
                  <span>{label}</span>
                  {enabled ? <Check className="size-3.5 text-success" /> : <X className="size-3.5 text-muted-foreground/70" />}
                </div>
              );
            })}
          </div>
          <p className="mt-3 text-[11px] leading-relaxed text-muted-foreground">
            Capabilities are reported by the running engine. Unavailable operations are disabled in the UI and their
            results are never simulated.
          </p>
        </section>

        <section className="glass-panel rounded-2xl p-5">
          <div className="flex items-center gap-2.5">
            <div className="grid size-9 place-items-center rounded-xl border border-accent/25 bg-accent/10 text-accent">
              <Terminal className="size-4" />
            </div>
            <div>
              <h2 className="text-[14.5px] font-semibold text-foreground">Desktop application</h2>
              <p className="text-[11px] text-muted-foreground">Electron shell and renderer versions</p>
            </div>
          </div>
          <Separator className="my-4" />
          <div className="divide-y divide-border/60">
            <InfoRow label="Application version" value={appInfo.data?.version ?? "0.1.0"} />
            <InfoRow label="Electron" value={appInfo.data?.electronVersion ?? "Unavailable"} mono />
            <InfoRow label="Host platform" value={appInfo.data ? `${appInfo.data.platform} / ${appInfo.data.arch}` : "Unavailable"} mono />
            <InfoRow label="Build mode" value={appInfo.data ? (appInfo.data.isPackaged ? "Packaged" : "Development") : "Unavailable"} />
          </div>
          <div className="mt-4 rounded-xl border border-border bg-black/25 px-3.5 py-3">
            <p className="flex items-center gap-2 text-[11.5px] font-medium text-secondary-foreground">
              <FileCode2 className="size-3.5 text-primary" />
              Development commands
            </p>
            <div className="mt-2 space-y-1 font-mono text-[11px] text-muted-foreground">
              <p>npm run native:test</p>
              <p>npm run native:build</p>
              <p>npm run dev</p>
            </div>
          </div>
        </section>

        <section className="glass-panel rounded-2xl p-5">
          <div className="flex items-center gap-2.5">
            <div className="grid size-9 place-items-center rounded-xl border border-warning/25 bg-warning/10 text-warning">
              <HardDrive className="size-4" />
            </div>
            <div>
              <h2 className="text-[14.5px] font-semibold text-foreground">Safety policy</h2>
              <p className="text-[11px] text-muted-foreground">Enforced in the native Rust layer and Electron shell</p>
            </div>
          </div>
          <Separator className="my-4" />
          <ul className="space-y-2.5 text-xs leading-relaxed text-muted-foreground">
            <li className="flex gap-2">
              <Check className="mt-0.5 size-3.5 shrink-0 text-success" />
              Source drives are opened read-only. On Windows, device handles are opened with GENERIC_READ only; on Linux, block devices use O_RDONLY.
            </li>
            <li className="flex gap-2">
              <Check className="mt-0.5 size-3.5 shrink-0 text-success" />
              No repair, format, write or destructive ioctl exists in the native workspace.
            </li>
            <li className="flex gap-2">
              <Check className="mt-0.5 size-3.5 shrink-0 text-success" />
              Recovery destinations are validated in the core crate and must not resolve to the source disk or its mount points.
            </li>
            <li className="flex gap-2">
              <Check className="mt-0.5 size-3.5 shrink-0 text-success" />
              Renderer runs with context isolation, sandbox, no Node integration and a whitelisted IPC bridge validated with Zod.
            </li>
            <li className="flex gap-2">
              <Check className="mt-0.5 size-3.5 shrink-0 text-success" />
              Source disk contents are never uploaded; the engine is a local process only.
            </li>
          </ul>
          <div className="mt-4 flex flex-wrap gap-2">
            <Badge variant="success" className="text-[10px]">
              Read-only enforced
            </Badge>
            <Badge variant="outline" className="text-[10px]">
              Local-only engine
            </Badge>
            <Button variant="ghost" size="sm" onClick={() => setActiveView("overview")}>
              Back to overview
            </Button>
          </div>
        </section>
      </div>
    </div>
  );
}
