import { AlertTriangle } from "lucide-react";

import { ENGINE_ERROR_COPY, type EngineErrorPayload } from "@shared/contracts";
import { Badge } from "@/components/ui/badge";
import { cn } from "@/lib/utils";

interface ErrorNoticeProps {
  error: EngineErrorPayload;
  className?: string;
}

/** Compact structured error display for non-fatal, section-level failures. */
export function ErrorNotice({ error, className }: ErrorNoticeProps) {
  const copy = ENGINE_ERROR_COPY[error.code] ?? {
    title: "Native engine request failed",
    hint: "Check the engine status and retry. No source drive changes were made."
  };
  return (
    <div
      role="alert"
      className={cn(
        "rounded-xl border border-destructive/25 bg-destructive/[0.07] px-4 py-3.5",
        className
      )}
    >
      <div className="flex items-start gap-3">
        <AlertTriangle className="mt-0.5 size-4 shrink-0 text-destructive" />
        <div className="min-w-0 space-y-1">
          <div className="flex flex-wrap items-center gap-2">
            <p className="text-[12.5px] font-semibold text-foreground">{copy.title}</p>
            <Badge variant="danger" className="font-mono text-[10px]">
              {error.code}
            </Badge>
          </div>
          <p className="text-xs leading-relaxed break-words text-muted-foreground">{error.message}</p>
          <p className="text-[11px] leading-relaxed text-muted-foreground/80">{copy.hint}</p>
        </div>
      </div>
    </div>
  );
}
