import { motion } from "framer-motion";
import { Database, HardDrive, LockKeyhole, Usb } from "lucide-react";

import type { Device } from "@shared/contracts";
import { Skeleton } from "@/components/ui/skeleton";
import { formatBytes } from "@/lib/format";

interface StatsRowProps {
  devices: Device[];
  loading: boolean;
}

export function StatsRow({ devices, loading }: StatsRowProps) {
  const disks = devices.filter((device) => device.kind === "disk").length;
  const volumes = devices.filter((device) => device.kind === "volume").length;
  const partitions = devices.reduce((total, device) => total + device.partitions.length, 0);
  const totalCapacity = devices.reduce((total, device) => total + device.sizeBytes, 0);
  const removable = devices.filter((device) => device.removable).length;
  const readable = devices.filter((device) => device.access.readable).length;

  const stats = [
    {
      label: "Storage devices",
      value: loading ? null : String(devices.length),
      detail: loading ? "Enumerating…" : `${disks} disk${disks === 1 ? "" : "s"} · ${volumes} volume${volumes === 1 ? "" : "s"} · ${partitions} partitions`,
      icon: HardDrive,
      tone: "text-primary",
      iconBg: "bg-primary/10 border-primary/20"
    },
    {
      label: "Total capacity",
      value: loading ? null : formatBytes(totalCapacity),
      detail: loading ? "Reading disk geometry…" : "Reported by the operating system",
      icon: Database,
      tone: "text-accent",
      iconBg: "bg-accent/10 border-accent/25"
    },
    {
      label: "Removable media",
      value: loading ? null : String(removable),
      detail: loading ? "Checking bus information…" : removable > 0 ? "USB / flash / memory cards" : "No removable devices detected",
      icon: Usb,
      tone: "text-warning",
      iconBg: "bg-warning/10 border-warning/20"
    },
    {
      label: "Readable now",
      value: loading ? null : `${readable}/${devices.length}`,
      detail: loading ? "Probing access…" : readable === devices.length && devices.length > 0 ? "Read-only handles available" : readable === 0 ? "Elevated access may be required" : "Some devices need elevation",
      icon: LockKeyhole,
      tone: readable === devices.length && devices.length > 0 ? "text-success" : "text-secondary-foreground",
      iconBg:
        readable === devices.length && devices.length > 0
          ? "bg-success/10 border-success/20"
          : "bg-white/[0.04] border-border"
    }
  ];

  return (
    <div className="grid gap-3 sm:grid-cols-2 xl:grid-cols-4">
      {stats.map((stat, index) => {
        const Icon = stat.icon;
        return (
          <motion.div
            key={stat.label}
            initial={{ opacity: 0, y: 10 }}
            animate={{ opacity: 1, y: 0 }}
            transition={{ duration: 0.35, delay: index * 0.05, ease: [0.16, 1, 0.3, 1] }}
            className="glass-subtle rounded-2xl p-4"
          >
            <div className="flex items-start justify-between gap-3">
              <div className="min-w-0">
                <p className="text-[10.5px] font-semibold tracking-[0.14em] text-muted-foreground uppercase">
                  {stat.label}
                </p>
                {stat.value === null ? (
                  <Skeleton className="mt-2 h-7 w-24" />
                ) : (
                  <p className="mt-1.5 text-2xl font-semibold tracking-tight text-foreground tabular-nums">
                    {stat.value}
                  </p>
                )}
                <p className="mt-1 truncate text-[11px] text-muted-foreground">{stat.detail}</p>
              </div>
              <div className={`grid size-9 shrink-0 place-items-center rounded-xl border ${stat.iconBg} ${stat.tone}`}>
                <Icon className="size-4" />
              </div>
            </div>
          </motion.div>
        );
      })}
    </div>
  );
}
