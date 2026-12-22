import { useEffect, useState } from "react";
import {
  Activity,
  AlertTriangle,
  CheckCircle2,
  HeartPulse,
  Loader2,
  ShieldCheck,
  Thermometer
} from "lucide-react";

import type { EngineErrorPayload, SmartHealth, SmartReport } from "@shared/contracts";
import { ErrorNotice } from "@/components/ErrorNotice";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { Separator } from "@/components/ui/separator";
import { formatBytes, formatCount } from "@/lib/format";
import { useDevices, useEngineStatus, useSmartQuery } from "@/lib/queries";
import { toEngineErrorPayload } from "@/lib/recoverx";
import { cn } from "@/lib/utils";

const HEALTH_META: Record<SmartHealth, { label: string; variant: "success" | "warning" | "danger" | "muted" }> = {
  healthy: { label: "Healthy", variant: "success" },
  warning: { label: "Warning", variant: "warning" },
  failing: { label: "Failing", variant: "danger" },
  unknown: { label: "Unknown", variant: "muted" }
};

export function SmartPage() {
  const engineStatus = useEngineStatus();
  const devicesQuery = useDevices();
  const querySmart = useSmartQuery();

  const devices = devicesQuery.data?.devices ?? [];
  const disks = devices.filter((device) => device.kind === "disk");
  const info = engineStatus.data?.info ?? null;
  const engineReady = engineStatus.data?.state === "ready";
  const smartAvailable = Boolean(info?.capabilities.smartMonitor);

  const [selectedDiskId, setSelectedDiskId] = useState("");
  const [report, setReport] = useState<SmartReport | null>(null);
  const [queryError, setQueryError] = useState<EngineErrorPayload | null>(null);

  useEffect(() => {
    if (disks.length === 0) {
      if (selectedDiskId) setSelectedDiskId("");
      setReport(null);
      return;
    }
    if (!disks.some((disk) => disk.id === selectedDiskId)) {
      setSelectedDiskId(disks[0].id);
      setReport(null);
      setQueryError(null);
    }
  }, [disks, selectedDiskId]);

  const handleSelectDisk = (diskId: string) => {
    if (querySmart.isPending) return;
    setSelectedDiskId(diskId);
    setReport(null);
    setQueryError(null);
  };

  const handleQuery = async () => {
    if (!selectedDiskId) return;
    setReport(null);
    setQueryError(null);
    try {
      const result = await querySmart.mutateAsync(selectedDiskId);
      setReport(result);
    } catch (error) {
      setQueryError(toEngineErrorPayload(error));
    }
  };

  const selectedDisk = disks.find((disk) => disk.id === selectedDiskId) ?? null;
  const health = report ? HEALTH_META[report.health] : null;
  const fatalEngineError = engineStatus.data?.state === "error" ? engineStatus.data.error : null;

  return (
    <div className="space-y-5">
      <section className="glass-panel relative overflow-hidden rounded-[22px] p-6 sm:p-8">
        <div className="pointer-events-none absolute -top-24 right-8 h-64 w-64 rounded-full bg-success/[0.09] blur-3xl" />
        <div className="relative flex flex-col gap-5 lg:flex-row lg:items-start lg:justify-between">
          <div className="max-w-3xl">
            <Badge variant={smartAvailable ? "success" : "warning"}>
              <ShieldCheck className="size-3" />
              {smartAvailable ? "Read-only SMART queries" : "SMART monitoring unavailable in this engine"}
            </Badge>
            <h1 className="mt-4 text-2xl font-semibold tracking-tight text-foreground sm:text-3xl">
              Check drive health without repair or self-test commands
            </h1>
            <p className="mt-3 text-[13px] leading-relaxed text-muted-foreground">
              SMART data is queried read-only from the selected physical disk. When the operating system or drive does
              not expose health data, RecoverX reports that honestly as unknown with the real diagnostic note; it never
              invents attributes, temperatures or a health verdict.
            </p>
          </div>
          <div className="grid w-full max-w-sm shrink-0 gap-2 rounded-2xl border border-border bg-black/25 p-4">
            <div className="flex items-center justify-between text-[11px]">
              <span className="text-muted-foreground">Physical disks</span>
              <span className="font-mono text-secondary-foreground">
                {devicesQuery.data ? disks.length : "—"}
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
              <span className="text-muted-foreground">SMART monitor capability</span>
              <Badge variant={smartAvailable ? "success" : "muted"} className="text-[10px]">
                {info ? (smartAvailable ? "Available" : "Unavailable") : "—"}
              </Badge>
            </div>
          </div>
        </div>
      </section>

      {fatalEngineError && <ErrorNotice error={fatalEngineError} />}
      {devicesQuery.isError && <ErrorNotice error={toEngineErrorPayload(devicesQuery.error)} />}

      <section className="glass-subtle rounded-2xl p-5">
        <h2 className="text-[14.5px] font-semibold text-foreground">Physical disks</h2>
        <p className="mt-0.5 text-xs text-muted-foreground">
          Select a disk and query its current SMART state. Only read-only health, temperature and attribute queries are
          issued.
        </p>

        {disks.length === 0 ? (
          <p className="mt-4 rounded-xl border border-dashed border-border px-4 py-6 text-center text-xs text-muted-foreground">
            No physical disks were reported by the native engine. Connect a drive and refresh.
          </p>
        ) : (
          <div className="mt-4 grid gap-2 md:grid-cols-2">
            {disks.map((disk) => {
              const selected = disk.id === selectedDiskId;
              return (
                <button
                  key={disk.id}
                  type="button"
                  onClick={() => handleSelectDisk(disk.id)}
                  disabled={querySmart.isPending}
                  aria-pressed={selected}
                  className={cn(
                    "flex items-center justify-between gap-3 rounded-xl border px-3.5 py-3 text-left transition-colors focus-visible:ring-2 focus-visible:ring-ring focus-visible:outline-none disabled:cursor-not-allowed",
                    selected
                      ? "border-primary/40 bg-primary/[0.07]"
                      : "border-border bg-black/20 hover:border-white/15"
                  )}
                >
                  <div className="min-w-0">
                    <p className="truncate text-[12.5px] font-medium text-foreground">
                      {disk.model?.trim() || disk.name}
                    </p>
                    <p className="truncate font-mono text-[10.5px] text-muted-foreground">
                      {disk.path} · {formatBytes(disk.sizeBytes)}
                      {disk.serial ? ` · ${disk.serial}` : ""}
                    </p>
                  </div>
                  <Badge variant={selected ? "default" : "outline"} className="shrink-0 text-[10px]">
                    {selected ? "Selected" : "Select"}
                  </Badge>
                </button>
              );
            })}
          </div>
        )}

        <div className="mt-4 flex flex-wrap items-center gap-2">
          <Button
            onClick={() => void handleQuery()}
            disabled={!engineReady || !smartAvailable || !selectedDiskId || querySmart.isPending}
          >
            {querySmart.isPending ? (
              <Loader2 className="size-4 animate-spin" />
            ) : (
              <Activity className="size-4" />
            )}
            {querySmart.isPending ? "Querying SMART…" : "Query SMART health"}
          </Button>
          {selectedDisk && (
            <span className="text-[11px] text-muted-foreground">
              Target: <span className="font-mono text-secondary-foreground">{selectedDisk.path}</span>
            </span>
          )}
          {!engineReady && <Badge variant="warning" className="text-[10px]">Engine is not ready</Badge>}
          {info && !smartAvailable && (
            <Badge variant="warning" className="text-[10px]">
              SMART monitoring is disabled in this engine build
            </Badge>
          )}
        </div>

        {queryError && <ErrorNotice error={queryError} className="mt-4" />}

        {report && (
          <div className="mt-4 space-y-4 rounded-xl border border-border bg-black/20 p-4">
            <div className="flex flex-wrap items-start justify-between gap-3">
              <div className="min-w-0">
                <div className="flex flex-wrap items-center gap-2">
                  <HeartPulse className="size-4 text-primary" />
                  <p className="text-[13px] font-semibold text-foreground">
                    {selectedDisk?.model?.trim() || selectedDisk?.name || report.deviceId}
                  </p>
                  {health && (
                    <Badge variant={health.variant} className="text-[10px]">
                      {health.label}
                    </Badge>
                  )}
                </div>
                <p className="mt-1 font-mono text-[10.5px] break-all text-muted-foreground">
                  {report.deviceId}
                </p>
              </div>
            </div>

            <div className="grid gap-3 sm:grid-cols-3">
              <div className="rounded-xl border border-border bg-black/20 p-3.5">
                <p className="flex items-center gap-1.5 text-[10.5px] tracking-wide text-muted-foreground uppercase">
                  <Thermometer className="size-3.5" />
                  Temperature
                </p>
                <p className="mt-1.5 font-mono text-[18px] text-foreground">
                  {report.temperatureCelsius !== null
                    ? `${report.temperatureCelsius} °C`
                    : "Not reported"}
                </p>
              </div>
              <div className="rounded-xl border border-border bg-black/20 p-3.5">
                <p className="flex items-center gap-1.5 text-[10.5px] tracking-wide text-muted-foreground uppercase">
                  <Activity className="size-3.5" />
                  Power-on hours
                </p>
                <p className="mt-1.5 font-mono text-[18px] text-foreground">
                  {report.powerOnHours !== null
                    ? formatCount(report.powerOnHours, "hour")
                    : "Not reported"}
                </p>
              </div>
              <div className="rounded-xl border border-border bg-black/20 p-3.5">
                <p className="flex items-center gap-1.5 text-[10.5px] tracking-wide text-muted-foreground uppercase">
                  <CheckCircle2 className="size-3.5" />
                  Attributes reported
                </p>
                <p className="mt-1.5 font-mono text-[18px] text-foreground">
                  {report.attributes.length}
                </p>
              </div>
            </div>

            {report.note && (
              <div className="flex items-start gap-2.5 rounded-lg border border-warning/20 bg-warning/[0.05] px-3.5 py-3">
                <AlertTriangle className="mt-0.5 size-3.5 shrink-0 text-warning" />
                <p className="text-[11.5px] leading-relaxed break-words text-muted-foreground">
                  <span className="font-medium text-secondary-foreground">Engine note: </span>
                  {report.note}
                </p>
              </div>
            )}

            {report.health === "unknown" && !report.note && (
              <p className="rounded-lg border border-border bg-black/20 px-3.5 py-3 text-[11.5px] leading-relaxed text-muted-foreground">
                The drive did not report a health verdict. No values are fabricated.
              </p>
            )}

            {report.attributes.length > 0 ? (
              <div className="overflow-x-auto rounded-xl border border-border">
                <table className="w-full min-w-[560px] text-left text-[11.5px]">
                  <thead className="border-b border-border bg-white/[0.02] text-[10px] tracking-wide text-muted-foreground uppercase">
                    <tr>
                      <th className="px-3 py-2 font-medium">ID</th>
                      <th className="px-3 py-2 font-medium">Attribute</th>
                      <th className="px-3 py-2 text-right font-medium">Raw</th>
                      <th className="px-3 py-2 text-right font-medium">Worst</th>
                      <th className="px-3 py-2 text-right font-medium">Threshold</th>
                      <th className="px-3 py-2 font-medium">Status</th>
                    </tr>
                  </thead>
                  <tbody className="divide-y divide-border/50">
                    {report.attributes.map((attribute) => (
                      <tr key={attribute.id} className={attribute.failing ? "bg-destructive/[0.06]" : undefined}>
                        <td className="px-3 py-2 font-mono text-muted-foreground">{attribute.id}</td>
                        <td className="px-3 py-2 text-secondary-foreground">{attribute.name}</td>
                        <td className="px-3 py-2 text-right font-mono text-secondary-foreground">
                          {attribute.rawValue}
                        </td>
                        <td className="px-3 py-2 text-right font-mono text-muted-foreground">
                          {attribute.worst}
                        </td>
                        <td className="px-3 py-2 text-right font-mono text-muted-foreground">
                          {attribute.threshold}
                        </td>
                        <td className="px-3 py-2">
                          <Badge variant={attribute.failing ? "danger" : "success"} className="text-[10px]">
                            {attribute.failing ? "Failing" : "OK"}
                          </Badge>
                        </td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            ) : (
              <p className="rounded-lg border border-border bg-black/20 px-3.5 py-3 text-[11.5px] text-muted-foreground">
                No SMART attribute table was returned for this drive.
              </p>
            )}
          </div>
        )}
      </section>

      <section className="grid gap-4 lg:grid-cols-3">
        {[
          {
            icon: HeartPulse,
            title: "Health attributes",
            body: "Reallocated sectors, pending sectors, wear indicators and NVMe data are read from the device response, never invented."
          },
          {
            icon: Thermometer,
            title: "Temperature & power-on hours",
            body: "Reported only when the drive or platform provides them, otherwise shown clearly as not reported."
          },
          {
            icon: ShieldCheck,
            title: "No destructive actions",
            body: "RecoverX never issues SMART self-tests, short/long tests or firmware updates. Queries are read-only."
          }
        ].map(({ icon: Icon, title, body }) => (
          <div key={title} className="glass-subtle rounded-2xl p-5">
            <div className="grid size-9 place-items-center rounded-xl border border-border bg-white/[0.03] text-success">
              <Icon className="size-4" />
            </div>
            <h3 className="mt-3 text-[14px] font-semibold text-foreground">{title}</h3>
            <p className="mt-1.5 text-xs leading-relaxed text-muted-foreground">{body}</p>
          </div>
        ))}
      </section>
    </div>
  );
}
