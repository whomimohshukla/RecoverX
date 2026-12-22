import type {
  AppInfo,
  Device,
  DeviceListResponse,
  DialogDirectoryInput,
  DialogOpenFileInput,
  DialogPathResult,
  DialogSaveFileInput,
  EngineErrorPayload,
  EngineStatus,
  FilesystemDetectInput,
  FilesystemDetection,
  ImagingStartInput,
  OpenImageInput,
  OperationCancelResult,
  OperationStarted,
  PartitionTable,
  RecoveryExportInput,
  RecoveryPreview,
  RecoveryPreviewInput,
  ScanStartInput,
  SmartReport
} from "@shared/contracts";
import type { IpcResult, RecoverxBridge } from "@shared/ipc";

export class RecoverxApiError extends Error {
  readonly code: string;
  readonly payload: EngineErrorPayload;

  constructor(payload: EngineErrorPayload) {
    super(payload.message);
    this.name = "RecoverxApiError";
    this.code = payload.code;
    this.payload = payload;
  }
}

function getBridge(): RecoverxBridge {
  const bridge = window.recoverx;
  if (!bridge) {
    throw new RecoverxApiError({
      code: "BRIDGE_UNAVAILABLE",
      message:
        "The RecoverX desktop bridge is unavailable. Launch the app through Electron (`npm run dev`) rather than a plain browser.",
      recoverable: false
    });
  }
  return bridge;
}

async function unwrap<T>(promise: Promise<IpcResult<T>>): Promise<T> {
  let result: IpcResult<T>;
  try {
    result = await promise;
  } catch (error) {
    throw new RecoverxApiError({
      code: "IPC_ERROR",
      message: error instanceof Error ? error.message : "Desktop IPC call failed",
      recoverable: false
    });
  }
  if (!result.ok) throw new RecoverxApiError(result.error);
  return result.value;
}

export const recoverxApi = {
  getAppInfo: (): Promise<AppInfo> => unwrap(getBridge().app.getInfo()),
  getEngineStatus: (): Promise<EngineStatus> => unwrap(getBridge().engine.getStatus()),
  restartEngine: (): Promise<EngineStatus> => unwrap(getBridge().engine.restart()),
  listDevices: (): Promise<DeviceListResponse> => unwrap(getBridge().devices.list()),
  getDevice: (id: string): Promise<Device> => unwrap(getBridge().devices.get({ id })),
  openImage: (input: OpenImageInput): Promise<Device> =>
    unwrap(getBridge().devices.openImage(input)),
  scanPartitions: (deviceId: string): Promise<PartitionTable> =>
    unwrap(getBridge().devices.scanPartitions({ deviceId })),
  detectFilesystem: (input: FilesystemDetectInput): Promise<FilesystemDetection> =>
    unwrap(getBridge().filesystems.detect(input)),
  startScan: (input: ScanStartInput): Promise<OperationStarted> =>
    unwrap(getBridge().scans.start(input)),
  cancelOperation: (operationId: string): Promise<OperationCancelResult> =>
    unwrap(getBridge().scans.cancel({ operationId })),
  previewFile: (input: RecoveryPreviewInput): Promise<RecoveryPreview> =>
    unwrap(getBridge().recovery.preview(input)),
  exportFiles: (input: RecoveryExportInput): Promise<OperationStarted> =>
    unwrap(getBridge().recovery.export(input)),
  startImaging: (input: ImagingStartInput): Promise<OperationStarted> =>
    unwrap(getBridge().imaging.start(input)),
  querySmart: (deviceId: string): Promise<SmartReport> =>
    unwrap(getBridge().smart.query({ deviceId })),
  pickDirectory: (input?: DialogDirectoryInput): Promise<DialogPathResult> =>
    unwrap(getBridge().dialogs.pickDirectory(input)),
  pickFile: (input?: DialogOpenFileInput): Promise<DialogPathResult> =>
    unwrap(getBridge().dialogs.pickFile(input)),
  saveFile: (input?: DialogSaveFileInput): Promise<DialogPathResult> =>
    unwrap(getBridge().dialogs.saveFile(input)),
  onEngineEvent: (listener: Parameters<RecoverxBridge["engine"]["onEvent"]>[0]) => {
    if (!window.recoverx) return () => undefined;
    return window.recoverx.engine.onEvent(listener);
  }
};

export function toEngineErrorPayload(error: unknown): EngineErrorPayload {
  if (error instanceof RecoverxApiError) return error.payload;
  if (error && typeof error === "object" && "payload" in error) {
    const payload = (error as { payload?: unknown }).payload;
    if (payload && typeof payload === "object" && "code" in payload && "message" in payload) {
      return payload as EngineErrorPayload;
    }
  }
  return {
    code: "IPC_ERROR",
    message: error instanceof Error ? error.message : "Unexpected desktop error",
    recoverable: false
  };
}
