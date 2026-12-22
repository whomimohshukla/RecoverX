import { HardDrive, Info, LockKeyhole, ShieldCheck } from "lucide-react";

import { Badge } from "@/components/ui/badge";

const GUARANTEES = [
  { icon: LockKeyhole, label: "Read-only device handles" },
  { icon: ShieldCheck, label: "No repair or format" },
  { icon: HardDrive, label: "Destination validation" }
];

export function SafetyBanner() {
  return (
    <section className="glass-subtle relative overflow-hidden rounded-2xl p-4 sm:p-5">
      <div className="pointer-events-none absolute -top-20 right-10 size-48 rounded-full bg-primary/10 blur-3xl" />
      <div className="relative flex flex-col gap-4 lg:flex-row lg:items-center lg:justify-between">
        <div className="flex items-start gap-3.5">
          <div className="grid size-10 shrink-0 place-items-center rounded-xl border border-success/25 bg-success/10 text-success shadow-[0_0_30px_-12px_rgba(52,226,162,0.8)]">
            <ShieldCheck className="size-5" />
          </div>
          <div>
            <div className="flex flex-wrap items-center gap-2">
              <h2 className="text-[14px] font-semibold text-foreground">Recovery safety is enforced by the native engine</h2>
              <Badge variant="success" className="text-[10px]">
                Read-only core
              </Badge>
            </div>
            <p className="mt-1 max-w-2xl text-xs leading-relaxed text-muted-foreground">
              RecoverX opens source devices with read-only handles, never repairs or formats them, and verifies that
              recovery destinations are not on the source device. Stop writing to a drive as soon as data loss occurs.
            </p>
            <div className="mt-3 flex flex-wrap gap-2">
              {GUARANTEES.map(({ icon: Icon, label }) => (
                <span
                  key={label}
                  className="inline-flex items-center gap-1.5 rounded-lg border border-white/[0.06] bg-black/20 px-2.5 py-1.5 text-[11px] text-secondary-foreground"
                >
                  <Icon className="size-3.5 text-success" />
                  {label}
                </span>
              ))}
            </div>
          </div>
        </div>

        <div className="flex max-w-sm items-start gap-2.5 rounded-xl border border-warning/15 bg-warning/[0.05] px-3.5 py-3">
          <Info className="mt-0.5 size-3.5 shrink-0 text-warning" />
          <p className="text-[11px] leading-relaxed text-muted-foreground">
            <span className="font-medium text-secondary-foreground">SSD &amp; overwrite warning:</span> TRIM and ongoing
            writes can permanently erase deleted data. Overwritten files cannot be recovered by any tool.
          </p>
        </div>
      </div>
    </section>
  );
}
