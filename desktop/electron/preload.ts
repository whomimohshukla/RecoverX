import { contextBridge, ipcRenderer } from "electron";

import type { RecoverxBridge } from "../shared/ipc";

/**
 * Sandboxed preload scripts can only `require("electron")`, so the renderer
 * channel names are mirrored here as a literal whitelist. Keep this object in
 * sync with `IPC_CHANNELS` in `shared/ipc.ts` (enforced by
 * `tests/preload-channels.test.ts`). The renderer never receives `ipcRenderer`,
 * Node primitives or arbitrary channel access.
 */
const CHANNELS = {
  appInfo: "recoverx:app:info",
  engineStatus: "recoverx:engine:status",
  engineRestart: "recoverx:engine:restart",
  devicesList: "recoverx:devices:list",
  devicesGet: "recoverx:devices:get",
  imagesOpen: "recoverx:images:open",
  partitionsScan: "recoverx:partitions:scan",
  filesystemsDetect: "recoverx:filesystems:detect",
  scanStart: "recoverx:scan:start",
  operationCancel: "recoverx:operations:cancel",
  recoveryPreview: "recoverx:recovery:preview",
  recoveryExport: "recoverx:recovery:export",
  imagingStart: "recoverx:imaging:start",
  smartQuery: "recoverx:smart:query",
  dialogDirectory: "recoverx:dialog:directory",
  dialogOpenFile: "recoverx:dialog:openFile",
  dialogSaveFile: "recoverx:dialog:saveFile",
  engineEvent: "recoverx:engine:event"
} as const;

const bridge: RecoverxBridge = {
  app: {
    getInfo: () => ipcRenderer.invoke(CHANNELS.appInfo)
  },
  engine: {
    getStatus: () => ipcRenderer.invoke(CHANNELS.engineStatus),
    restart: () => ipcRenderer.invoke(CHANNELS.engineRestart),
    onEvent: (listener) => {
      const handler = (_event: Electron.IpcRendererEvent, payload: unknown) => {
        listener(payload as Parameters<typeof listener>[0]);
      };
      ipcRenderer.on(CHANNELS.engineEvent, handler);
      return () => {
        ipcRenderer.removeListener(CHANNELS.engineEvent, handler);
      };
    }
  },
  devices: {
    list: () => ipcRenderer.invoke(CHANNELS.devicesList),
    get: (input) => ipcRenderer.invoke(CHANNELS.devicesGet, input),
    openImage: (input) => ipcRenderer.invoke(CHANNELS.imagesOpen, input),
    scanPartitions: (input) => ipcRenderer.invoke(CHANNELS.partitionsScan, input)
  },
  filesystems: {
    detect: (input) => ipcRenderer.invoke(CHANNELS.filesystemsDetect, input)
  },
  scans: {
    start: (input) => ipcRenderer.invoke(CHANNELS.scanStart, input),
    cancel: (input) => ipcRenderer.invoke(CHANNELS.operationCancel, input)
  },
  recovery: {
    preview: (input) => ipcRenderer.invoke(CHANNELS.recoveryPreview, input),
    export: (input) => ipcRenderer.invoke(CHANNELS.recoveryExport, input)
  },
  imaging: {
    start: (input) => ipcRenderer.invoke(CHANNELS.imagingStart, input)
  },
  smart: {
    query: (input) => ipcRenderer.invoke(CHANNELS.smartQuery, input)
  },
  dialogs: {
    pickDirectory: (input) => ipcRenderer.invoke(CHANNELS.dialogDirectory, input),
    pickFile: (input) => ipcRenderer.invoke(CHANNELS.dialogOpenFile, input),
    saveFile: (input) => ipcRenderer.invoke(CHANNELS.dialogSaveFile, input)
  }
};

contextBridge.exposeInMainWorld("recoverx", bridge);
