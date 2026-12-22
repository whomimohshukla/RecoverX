import { AnimatePresence, motion } from "framer-motion";

import { DeviceDetailsDialog } from "@/components/dashboard/DeviceDetailsDialog";
import { Sidebar } from "@/components/layout/Sidebar";
import { Topbar } from "@/components/layout/Topbar";
import { DashboardPage } from "@/pages/DashboardPage";
import { DrivesPage } from "@/pages/DrivesPage";
import { ImagingPage } from "@/pages/ImagingPage";
import { RecoveryPage } from "@/pages/RecoveryPage";
import { SettingsPage } from "@/pages/SettingsPage";
import { SmartPage } from "@/pages/SmartPage";
import { useAppStore } from "@/stores/app-store";

export function AppShell() {
  const activeView = useAppStore((state) => state.activeView);

  return (
    <div className="app-backdrop flex h-full w-full overflow-hidden">
      <Sidebar />
      <div className="relative z-10 flex min-w-0 flex-1 flex-col">
        <Topbar />
        <main className="relative flex-1 overflow-y-auto px-6 pt-6 pb-12 xl:px-8">
          <div className="mx-auto w-full max-w-[1480px]">
            <AnimatePresence mode="wait" initial={false}>
              <motion.div
                key={activeView}
                initial={{ opacity: 0, y: 8 }}
                animate={{ opacity: 1, y: 0 }}
                exit={{ opacity: 0, y: -6 }}
                transition={{ duration: 0.22, ease: [0.16, 1, 0.3, 1] }}
              >
                {activeView === "overview" && <DashboardPage />}
                {activeView === "drives" && <DrivesPage />}
                {activeView === "recovery" && <RecoveryPage />}
                {activeView === "imaging" && <ImagingPage />}
                {activeView === "smart" && <SmartPage />}
                {activeView === "settings" && <SettingsPage />}
              </motion.div>
            </AnimatePresence>
          </div>
        </main>
      </div>
      <DeviceDetailsDialog />
    </div>
  );
}
