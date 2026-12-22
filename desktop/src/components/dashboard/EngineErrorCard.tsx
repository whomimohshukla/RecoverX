import { AlertTriangle, RefreshCw, RotateCcw, Terminal } from "lucide-react";

import { ENGINE_ERROR_COPY, type EngineErrorPayload } from "@shared/contracts";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { useRestartEngine } from "@/lib/queries";
import { cn } from "@/lib/utils";

interface EngineErrorCardProps {
  error: EngineErrorPayload;
  onRetry?: () => void;
  retrying?: boolean;
  className?: string;
}

export function EngineErrorCard({ error, onRetry, retrying, className }: EngineErrorCardProps) {
  const copy = ENGINE_ERROR_COPY[error.code] ?? {
    title: "Native engine request failed",
    hint: "Check the engine status and retry. No source drive changes were made."
  };
  const restart = useRestartEngine();
  const canRestart = !["UNTRUSTED_SENDER", "INVALID_INPUT", "BRIDGE_UNAVAILABLE"].includes(error.code);
  const showBuildCommand = error.code === "ENGINE_NOT_FOUND";

  return (
    <div
      className={cn(
        "glass-panel rounded-2xl border-destructive/25 bg-gradient-to-br from-destructive/[0.09] via-transparent to-transparent p-5",
        className
      )}
      role="alert"
    >
      <div className="flex flex-col gap-4 sm:flex-row sm:items-start sm:justify-between">
        <div className="flex min-w-0 gap-3.5">
          <div className="grid size-10 shrink-0 place-items-center rounded-xl border border-destructive/25 bg-destructive/10 text-destructive">
            <AlertTriangle className="size-5" />
          </div>
          <div className="min-w-0">
            <div className="flex flex-wrap items-center gap-2">
              <h3 className="text-[15px] font-semibold text-foreground">{copy.title}</h3>
              <Badge variant="danger" className="font-mono text-[10px]">
                {error.code}
              </Badge>
            </div>
            <p className="mt-1.5 text-[13px] leading-relaxed text-muted-foreground">{error.message}</p>
            <p className="mt-2 text-xs leading-relaxed text-muted-foreground/80">{copy.hint}</p>
            {showBuildCommand && (
              <div className="mt-3 flex items-center gap-2 rounded-lg border border-border bg-black/30 px-3 py-2 font-mono text-[11px] text-secondary-foreground">
                <Terminal className="size-3.5 shrink-0 text-primary" />
                npm run native:build
              </div>
            )}
          </div>
        </div>
        <div className="flex shrink-0 flex-wrap gap-2">
          {onRetry && (
            <Button variant="secondary" size="sm" onClick={onRetry} disabled={retrying}>
              <RefreshCw className={cn("size-3.5", retrying && "animate-spin")} />
              Retry
            </Button>
          )}
          {canRestart && (
            <Button
              variant="outline"
              size="sm"
              onClick={() => restart.mutate()}
              disabled={restart.isPending}
            >
              <RotateCcw className={cn("size-3.5", restart.isPending && "animate-spin")} />
              Restart engine
            </Button>
          )}
        </div>
      </div>
    </div>
  );
}
