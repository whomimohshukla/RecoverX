import { useId } from "react";

import { cn } from "@/lib/utils";

export function LogoMark({ className }: { className?: string }) {
  const gradientId = useId();
  return (
    <div
      className={cn(
        "relative grid size-10 shrink-0 place-items-center rounded-xl border border-primary/25 bg-gradient-to-br from-[#12253c] to-[#08111e] shadow-[0_0_28px_-10px_rgba(63,227,255,0.7)]",
        className
      )}
    >
      <svg viewBox="0 0 40 40" className="size-7" fill="none" aria-hidden="true">
        <defs>
          <linearGradient id={gradientId} x1="6" y1="5" x2="34" y2="35" gradientUnits="userSpaceOnUse">
            <stop stopColor="#63ecff" />
            <stop offset="1" stopColor="#9b8bff" />
          </linearGradient>
        </defs>
        <path
          d="M20 3.5c7.2 0 13.2 4.6 15.2 11"
          stroke={`url(#${gradientId})`}
          strokeWidth="2.2"
          strokeLinecap="round"
          opacity="0.75"
        />
        <path
          d="M35.6 9.2l-.6 5.8-5.6-1.6"
          stroke={`url(#${gradientId})`}
          strokeWidth="2.2"
          strokeLinecap="round"
          strokeLinejoin="round"
        />
        <path
          d="M12 12h10.2a6.3 6.3 0 0 1 6.3 6.3v.2a6.3 6.3 0 0 1-6.3 6.3H12V12Z"
          stroke={`url(#${gradientId})`}
          strokeWidth="2.4"
          strokeLinejoin="round"
        />
        <path
          d="M12 28.4V12M18.3 24.8 26.8 30"
          stroke={`url(#${gradientId})`}
          strokeWidth="2.4"
          strokeLinecap="round"
        />
      </svg>
    </div>
  );
}

export function LogoLockup({ compact = false }: { compact?: boolean }) {
  return (
    <div className="flex items-center gap-3">
      <LogoMark />
      {!compact && (
        <div className="min-w-0">
          <div className="flex items-center gap-2">
            <span className="text-[17px] font-semibold tracking-tight text-foreground">RecoverX</span>
            <span className="rounded-md border border-primary/25 bg-primary/10 px-1.5 py-0.5 text-[9px] font-semibold tracking-[0.16em] text-primary">
              DESKTOP
            </span>
          </div>
          <p className="mt-0.5 text-[10.5px] font-medium tracking-[0.14em] text-muted-foreground uppercase">
            Data Recovery Suite
          </p>
        </div>
      )}
    </div>
  );
}
