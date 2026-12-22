import { create } from "zustand";

export type AppView = "overview" | "drives" | "recovery" | "imaging" | "smart" | "settings";

interface AppState {
  activeView: AppView;
  selectedDeviceId: string | null;
  driveFilter: "all" | "removable" | "internal" | "system";
  driveSearch: string;
  setActiveView: (view: AppView) => void;
  setSelectedDeviceId: (id: string | null) => void;
  setDriveFilter: (filter: AppState["driveFilter"]) => void;
  setDriveSearch: (value: string) => void;
}

export const useAppStore = create<AppState>((set) => ({
  activeView: "overview",
  selectedDeviceId: null,
  driveFilter: "all",
  driveSearch: "",
  setActiveView: (activeView) => set({ activeView }),
  setSelectedDeviceId: (selectedDeviceId) => set({ selectedDeviceId }),
  setDriveFilter: (driveFilter) => set({ driveFilter }),
  setDriveSearch: (driveSearch) => set({ driveSearch })
}));
