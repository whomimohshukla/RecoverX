import { useEffect } from "react";
import { QueryClient, QueryClientProvider } from "@tanstack/react-query";
import { MotionConfig } from "framer-motion";

import { EngineStatusSchema, EngineEventSchema } from "@shared/contracts";
import { AppShell } from "@/components/layout/AppShell";
import { TooltipProvider } from "@/components/ui/tooltip";
import { queryKeys } from "@/lib/queries";
import { recoverxApi } from "@/lib/recoverx";
import { ingestEngineEvent } from "@/stores/operation-store";

const queryClient = new QueryClient({
  defaultOptions: {
    queries: {
      refetchOnWindowFocus: false,
      retry: false
    }
  }
});

function EngineEventBridge() {
  useEffect(() => {
    return recoverxApi.onEngineEvent((rawEvent) => {
      const event = EngineEventSchema.safeParse(rawEvent);
      if (!event.success) return;
      ingestEngineEvent(event.data);
      if (event.data.type !== "engine.status") return;
      const status = EngineStatusSchema.safeParse(event.data.payload);
      if (!status.success) return;
      const previous = queryClient.getQueryData<{ state?: string }>(queryKeys.engineStatus);
      queryClient.setQueryData(queryKeys.engineStatus, status.data);
      if (status.data.state === "ready" && previous?.state !== "ready") {
        void queryClient.invalidateQueries({ queryKey: queryKeys.devices });
        void queryClient.invalidateQueries({ queryKey: queryKeys.appInfo });
      }
    });
  }, []);
  return null;
}

export default function App() {
  return (
    <QueryClientProvider client={queryClient}>
      <TooltipProvider delayDuration={220}>
        <MotionConfig reducedMotion="user">
          <EngineEventBridge />
          <AppShell />
        </MotionConfig>
      </TooltipProvider>
    </QueryClientProvider>
  );
}
