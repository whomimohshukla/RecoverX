import { motion } from "framer-motion";
import { ArrowRight, BookOpen, HardDrive, LockKeyhole, ScanLine, ShieldCheck } from "lucide-react";

import type { Device, EngineInfo } from "@shared/contracts";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { formatBytes } from "@/lib/format";

interface HeroProps {
  devices: Device[];
  info: EngineInfo | null;
  loading: boolean;
  onInspectDrives: () => void;
  onOpenGuide: () => void;
}

export function Hero({ devices, info, loading, onInspectDrives, onOpenGuide }: HeroProps) {
  const totalCapacity = devices.reduce((total, device) => total + device.sizeBytes, 0);
  const removable = devices.filter((device) => device.removable).length;

  return (
    <section className="glass-panel relative overflow-hidden rounded-[22px] p-6 sm:p-8">
      <div className="pointer-events-none absolute -top-36 right-[-80px] h-[420px] w-[420px] rounded-full bg-primary/[0.14] blur-3xl" />
      <div className="pointer-events-none absolute -bottom-40 left-1/3 h-[360px] w-[360px] rounded-full bg-accent/[0.12] blur-3xl" />
      <div className="noise-overlay pointer-events-none absolute inset-0 opacity-[0.025]" />

      <div className="relative grid gap-8 xl:grid-cols-[minmax(0,1.25fr)_minmax(300px,0.75fr)] xl:items-center">
        <div className="min-w-0">
          <div className="inline-flex items-center gap-2 rounded-full border border-primary/20 bg-primary/[0.07] px-3 py-1.5">
            <span className="relative flex size-1.5">
              <span className="absolute inline-flex size-full animate-ping rounded-full bg-primary opacity-60" />
              <span className="relative inline-flex size-1.5 rounded-full bg-primary" />
            </span>
            <span className="text-[10px] font-semibold tracking-[0.18em] text-primary uppercase">
              Read-only recovery workspace
            </span>
          </div>

          <h1 className="mt-5 max-w-2xl text-[34px] leading-[1.08] font-semibold tracking-[-0.03em] text-balance sm:text-[42px]">
            <span className="text-gradient">Bring your files back.</span>
            <br />
            <span className="text-foreground">Without touching the source.</span>
          </h1>

          <p className="mt-4 max-w-xl text-[13.5px] leading-relaxed text-muted-foreground">
            RecoverX inspects connected drives through a native Rust engine using read-only handles. Discover your
            storage safely, scan deleted entries, preview real bytes and export verified copies without risking the
            data that is still there.
          </p>

          <div className="mt-6 flex flex-wrap items-center gap-3">
            <Button size="lg" onClick={onInspectDrives}>
              <ScanLine className="size-4" />
              Inspect connected drives
              <ArrowRight className="size-4" />
            </Button>
            <Button size="lg" variant="secondary" onClick={onOpenGuide}>
              <BookOpen className="size-4" />
              How recovery works
            </Button>
          </div>

          <div className="mt-6 flex flex-wrap items-center gap-x-5 gap-y-2 text-[11px] text-muted-foreground">
            <span className="inline-flex items-center gap-1.5">
              <ShieldCheck className="size-3.5 text-success" />
              No automatic repair or format
            </span>
            <span className="inline-flex items-center gap-1.5">
              <LockKeyhole className="size-3.5 text-primary" />
              Sources opened read-only
            </span>
            <span className="inline-flex items-center gap-1.5">
              <HardDrive className="size-3.5 text-accent" />
              Windows &amp; Linux native discovery
            </span>
          </div>
        </div>

        <div className="relative mx-auto flex w-full max-w-[340px] items-center justify-center">
          <div className="relative aspect-square w-full max-w-[300px]">
            <div className="absolute inset-[9%] rounded-full border border-primary/15 bg-[radial-gradient(circle_at_50%_35%,rgba(63,227,255,0.12),rgba(7,13,22,0.75)_62%)] shadow-[inset_0_0_60px_rgba(63,227,255,0.08)]" />
            <motion.div
              className="absolute inset-[3%] rounded-full border border-dashed border-primary/20"
              animate={{ rotate: 360 }}
              transition={{ duration: 48, repeat: Infinity, ease: "linear" }}
            >
              <span className="absolute top-1/2 -left-1 size-2 -translate-y-1/2 rounded-full bg-primary shadow-[0_0_12px_rgba(63,227,255,0.9)]" />
            </motion.div>
            <motion.div
              className="absolute inset-[17%] rounded-full border border-accent/20"
              animate={{ rotate: -360 }}
              transition={{ duration: 36, repeat: Infinity, ease: "linear" }}
            >
              <span className="absolute top-[8%] left-[14%] size-1.5 rounded-full bg-accent shadow-[0_0_10px_rgba(143,125,255,0.9)]" />
            </motion.div>
            <svg viewBox="0 0 200 200" className="absolute inset-0 size-full" aria-hidden="true">
              <circle cx="100" cy="100" r="70" fill="none" stroke="rgba(151,181,219,0.1)" strokeWidth="1" />
              <circle
                cx="100"
                cy="100"
                r="54"
                fill="none"
                stroke="url(#orbit-gradient)"
                strokeWidth="2"
                strokeDasharray="70 270"
                strokeLinecap="round"
              />
              <defs>
                <linearGradient id="orbit-gradient" x1="40" y1="40" x2="160" y2="160" gradientUnits="userSpaceOnUse">
                  <stop stopColor="#53e8ff" />
                  <stop offset="1" stopColor="#9c8bff" />
                </linearGradient>
              </defs>
            </svg>
            <div className="absolute inset-0 flex flex-col items-center justify-center text-center">
              <span className="text-[10px] font-semibold tracking-[0.2em] text-muted-foreground uppercase">
                Detected storage
              </span>
              {loading ? (
                <span className="mt-2 text-4xl font-semibold tracking-tight text-foreground/50">—</span>
              ) : (
                <span className="mt-1 text-5xl font-semibold tracking-[-0.04em] text-foreground tabular-nums">
                  {devices.length}
                </span>
              )}
              <span className="mt-1 text-[11px] text-muted-foreground">
                {devices.length === 1 ? "device connected" : "devices connected"}
              </span>
              <div className="mt-3 flex flex-col items-center gap-1.5 text-[11px]">
                <Badge variant="outline" className="border-white/10 bg-black/20 text-secondary-foreground">
                  {loading ? "Probing…" : formatBytes(totalCapacity)}
                </Badge>
                {!loading && removable > 0 && (
                  <span className="text-[10px] text-muted-foreground">{removable} removable</span>
                )}
              </div>
            </div>
          </div>
          <div className="absolute -right-1 bottom-3 rounded-xl border border-border bg-[#0a1322]/90 px-3 py-2 shadow-xl backdrop-blur sm:right-0">
            <div className="flex items-center gap-2">
              <span
                className={`size-1.5 rounded-full ${
                  info?.elevated ? "bg-success shadow-[0_0_8px_rgba(52,226,162,0.9)]" : "bg-warning"
                }`}
              />
              <span className="text-[10.5px] font-medium text-secondary-foreground">
                {info ? (info.elevated ? "Elevated read-only access" : "Standard permissions") : "Engine starting…"}
              </span>
            </div>
          </div>
        </div>
      </div>
    </section>
  );
}
