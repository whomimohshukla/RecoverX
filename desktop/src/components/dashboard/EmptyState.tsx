import { HardDrive, RefreshCw } from "lucide-react";

import { Button } from "@/components/ui/button";
import { cn } from "@/lib/utils";

interface EmptyStateProps {
  title: string;
  description: string;
  onRefresh?: () => void;
  refreshing?: boolean;
  className?: string;
}

export function EmptyState({ title, description, onRefresh, refreshing, className }: EmptyStateProps) {
  return (
    <div
      className={cn(
        "glass-subtle flex flex-col items-center justify-center rounded-2xl border-dashed px-6 py-14 text-center",
        className
      )}
    >
      <div className="grid size-14 place-items-center rounded-2xl border border-border bg-white/[0.03] text-muted-foreground">
        <HardDrive className="size-6" />
      </div>
      <h3 className="mt-4 text-[15px] font-semibold text-foreground">{title}</h3>
      <p className="mt-1.5 max-w-md text-xs leading-relaxed text-muted-foreground">{description}</p>
      {onRefresh && (
        <Button variant="secondary" size="sm" className="mt-4" onClick={onRefresh} disabled={refreshing}>
          <RefreshCw className={cn("size-3.5", refreshing && "animate-spin")} />
          Refresh devices
        </Button>
      )}
    </div>
  );
}
