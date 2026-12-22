import type {
  AppInfo,
  Device,
  DeviceIdInput,
  DeviceIdRequest,
  DeviceListResponse,
  DialogDirectoryInput,
  DialogOpenFileInput,
  DialogPathResult,
  DialogSaveFileInput,
  EngineErrorPayload,
  EngineEvent,
  EngineStatus,
  FilesystemDetectInput,
  FilesystemDetection,
  ImageReport,
  ImagingStartInput,
  OpenImageInput,
  OperationCancelInput,
  OperationCancelResult,
  OperationStarted,
  PartitionTable,
  RecoveryExportInput,
  RecoveryPreview,
  RecoveryPreviewInput,
  RecoveryReport,
  ScanStartInput,
  ScanResult,
  SmartReport
} from "./contracts";

/** Whitelisted IPC channels. Never expose raw `ipcRenderer` to the renderer. */
export const IPC_CHANNELS = {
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

export type IpcChannel = (typeof IPC_CHANNELS)[keyof typeof IPC_CHANNELS];

/**
 * Structured IPC envelope. Errors always travel as validated data instead of
 * losing their code across Electron's error serialization.
 */
export type IpcResult<T> =
  | { ok: true; value: T }
  | { ok: false; error: EngineErrorPayload };

/** API surface exposed by the secure preload bridge as `window.recoverx`. */
export interface RecoverxBridge {
  app: {
    getInfo(): Promise<IpcResult<AppInfo>>;
  };
  engine: {
    getStatus(): Promise<IpcResult<EngineStatus>>;
    restart(): Promise<IpcResult<EngineStatus>>;
    onEvent(listener: (event: EngineEvent) => void): () => void;
  };
  devices: {
    list(): Promise<IpcResult<DeviceListResponse>>;
    get(input: DeviceIdInput): Promise<IpcResult<Device>>;
    openImage(input: OpenImageInput): Promise<IpcResult<Device>>;
    scanPartitions(input: DeviceIdRequest): Promise<IpcResult<PartitionTable>>;
  };
  filesystems: {
    detect(input: FilesystemDetectInput): Promise<IpcResult<FilesystemDetection>>;
  };
  scans: {
    start(input: ScanStartInput): Promise<IpcResult<OperationStarted>>;
    cancel(input: OperationCancelInput): Promise<IpcResult<OperationCancelResult>>;
  };
  recovery: {
    preview(input: RecoveryPreviewInput): Promise<IpcResult<RecoveryPreview>>;
    export(input: RecoveryExportInput): Promise<IpcResult<OperationStarted>>;
  };
  imaging: {
    start(input: ImagingStartInput): Promise<IpcResult<OperationStarted>>;
  };
  smart: {
    query(input: DeviceIdRequest): Promise<IpcResult<SmartReport>>;
  };
  dialogs: {
    pickDirectory(input?: DialogDirectoryInput): Promise<IpcResult<DialogPathResult>>;
    pickFile(input?: DialogOpenFileInput): Promise<IpcResult<DialogPathResult>>;
    saveFile(input?: DialogSaveFileInput): Promise<IpcResult<DialogPathResult>>;
  };
}

// Response payload types are re-exported for callers that need them alongside
// the bridge. They travel through engine operation events rather than direct
// IPC calls, but the bridge typing references them for clarity.
export type {
  ImageReport,
  RecoveryReport,
  ScanResult
};

declare global {
  interface Window {
    recoverx?: RecoverxBridge;
  }
}
