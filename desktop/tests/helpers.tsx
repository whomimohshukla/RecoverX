import type { ReactNode } from "react";

/** Minimal tooltip provider replacement for tests that do not exercise tooltips. */
export function LightweightTooltipProvider({ children }: { children: ReactNode }) {
  return <>{children}</>;
}
