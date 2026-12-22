import { app, dialog, ipcMain, type BrowserWindow, type IpcMainInvokeEvent } from "electron";
import type { ZodType } from "zod";

import {
  AppInfoSchema,
  DeviceIdInputSchema,
  DeviceIdRequestSchema,
  DeviceListResponseSchema,
  DeviceSchema,
  DialogDirectoryInputSchema,
  DialogOpenFileInputSchema,
  DialogPathResultSchema,
  DialogSaveFileInputSchema,
  EmptyInputSchema,
  FilesystemDetectInputSchema,
  FilesystemDetectionSchema,
  ImagingStartInputSchema,
  OpenImageInputSchema,
  OperationCancelInputSchema,
  OperationCancelResultSchema,
  OperationStartedSchema,
  PartitionTableSchema,
  RecoveryExportInputSchema,
  RecoveryPreviewInputSchema,
  RecoveryPreviewSchema,
  ScanStartInputSchema,
  SmartReportSchema,
  type EngineErrorPayload
} from "../shared/contracts";
import { IPC_CHANNELS, type IpcResult } from "../shared/ipc";
import { EngineClientError, type EngineClient } from "./engine/EngineClient";
import { isAllowedRendererUrl, type RendererLocationPolicy } from "./security";

function toErrorPayload(error: unknown): EngineErrorPayload {
  if (error instanceof EngineClientError) return error.payload;
  if (error && typeof error === "object" && "issues" in error) {
    const issues = (error as { issues?: unknown }).issues;
    return {
      code: "INVALID_ENGINE_RESPONSE",
      message: "Native engine returned a response that did not match the protocol contract",
      details: Array.isArray(issues) ? issues.slice(0, 5) : issues,
      recoverable: false
    };
  }
  return {
    code: "IPC_ERROR",
    message: error instanceof Error ? error.message : "Unexpected desktop error",
    recoverable: false
  };
}

function isTrustedSender(
  event: IpcMainInvokeEvent,
  window: BrowserWindow | null,
  policy: RendererLocationPolicy
): boolean {
  if (!window || window.isDestroyed()) return false;
  if (event.sender !== window.webContents) return false;
  const frameUrl = event.senderFrame?.url;
  if (!frameUrl) return false;
  return isAllowedRendererUrl(frameUrl, policy);
}

export function registerIpcHandlers(
  engine: EngineClient,
  getWindow: () => BrowserWindow | null,
  policy: RendererLocationPolicy
): void {
  const handle = <TInput, TOutput>(
    channel: string,
    schema: ZodType<TInput>,
    handler: (input: TInput) => Promise<TOutput>
  ) => {
    ipcMain.handle(channel, async (event, rawInput): Promise<IpcResult<TOutput>> => {
      if (!isTrustedSender(event, getWindow(), policy)) {
        return {
          ok: false,
          error: {
            code: "UNTRUSTED_SENDER",
            message: "Rejected IPC request from an untrusted frame",
            recoverable: false
          }
        };
      }
      const parsed = schema.safeParse(rawInput);
      if (!parsed.success) {
        return {
          ok: false,
          error: {
            code: "INVALID_INPUT",
            message: "Invalid IPC request payload",
            details: parsed.error.issues.slice(0, 5),
            recoverable: false
          }
        };
      }
      try {
        return { ok: true, value: await handler(parsed.data) };
      } catch (error) {
        return { ok: false, error: toErrorPayload(error) };
      }
    });
  };

  handle(IPC_CHANNELS.appInfo, EmptyInputSchema, async () => {
    const platform =
      process.platform === "win32"
        ? "windows"
        : process.platform === "linux"
          ? "linux"
          : "unsupported";
    return AppInfoSchema.parse({
      name: "RecoverX",
      version: app.getVersion(),
      platform,
      arch: process.arch,
      isPackaged: app.isPackaged,
      electronVersion: process.versions.electron ?? "unknown",
      engineStatus: engine.getStatus()
    });
  });

  handle(IPC_CHANNELS.engineStatus, EmptyInputSchema, async () => engine.getStatus());

  handle(IPC_CHANNELS.engineRestart, EmptyInputSchema, async () => engine.restart());

  handle(IPC_CHANNELS.devicesList, EmptyInputSchema, async () => {
    const raw = await engine.request("devices.list", {});
    return DeviceListResponseSchema.parse(raw);
  });

  handle(IPC_CHANNELS.devicesGet, DeviceIdInputSchema, async (input) => {
    const raw = await engine.request("devices.get", { id: input.id });
    return DeviceSchema.parse(raw);
  });

  handle(IPC_CHANNELS.imagesOpen, OpenImageInputSchema, async (input) => {
    const raw = await engine.request(
      "images.open",
      { path: input.path },
      { timeoutMs: 20_000 }
    );
    return DeviceSchema.parse(raw);
  });

  handle(IPC_CHANNELS.partitionsScan, DeviceIdRequestSchema, async (input) => {
    const raw = await engine.request(
      "partitions.scan",
      { deviceId: input.deviceId },
      { timeoutMs: 30_000 }
    );
    return PartitionTableSchema.parse(raw);
  });

  handle(IPC_CHANNELS.filesystemsDetect, FilesystemDetectInputSchema, async (input) => {
    const raw = await engine.request(
      "filesystems.detect",
      { deviceId: input.deviceId, partitionId: input.partitionId ?? null },
      { timeoutMs: 20_000 }
    );
    return FilesystemDetectionSchema.parse(raw);
  });

  handle(IPC_CHANNELS.scanStart, ScanStartInputSchema, async (input) => {
    const raw = await engine.request("scan.start", { ...input }, { timeoutMs: 30_000 });
    return OperationStartedSchema.parse(raw);
  });

  handle(IPC_CHANNELS.operationCancel, OperationCancelInputSchema, async (input) => {
    const raw = await engine.request(
      "operations.cancel",
      { operationId: input.operationId },
      { timeoutMs: 10_000 }
    );
    return OperationCancelResultSchema.parse(raw);
  });

  handle(IPC_CHANNELS.recoveryPreview, RecoveryPreviewInputSchema, async (input) => {
    const raw = await engine.request("recovery.preview", { ...input }, { timeoutMs: 60_000 });
    return RecoveryPreviewSchema.parse(raw);
  });

  handle(IPC_CHANNELS.recoveryExport, RecoveryExportInputSchema, async (input) => {
    const raw = await engine.request("recovery.export", { ...input }, { timeoutMs: 30_000 });
    return OperationStartedSchema.parse(raw);
  });

  handle(IPC_CHANNELS.imagingStart, ImagingStartInputSchema, async (input) => {
    const raw = await engine.request("imaging.start", { ...input }, { timeoutMs: 30_000 });
    return OperationStartedSchema.parse(raw);
  });

  handle(IPC_CHANNELS.smartQuery, DeviceIdRequestSchema, async (input) => {
    const raw = await engine.request(
      "smart.query",
      { deviceId: input.deviceId },
      { timeoutMs: 60_000 }
    );
    return SmartReportSchema.parse(raw);
  });

  handle(IPC_CHANNELS.dialogDirectory, DialogDirectoryInputSchema, async (input) => {
    const window = getWindow();
    const options: Electron.OpenDialogOptions = {
      title: input?.title ?? "Choose destination folder",
      properties: ["openDirectory", "createDirectory"]
    };
    const result = window
      ? await dialog.showOpenDialog(window, options)
      : await dialog.showOpenDialog(options);
    return DialogPathResultSchema.parse({
      path: result.canceled ? null : (result.filePaths[0] ?? null)
    });
  });

  handle(IPC_CHANNELS.dialogOpenFile, DialogOpenFileInputSchema, async (input) => {
    const window = getWindow();
    const options: Electron.OpenDialogOptions = {
      title: input?.title ?? "Open disk image",
      properties: ["openFile"],
      filters: [
        { name: "Disk images", extensions: ["img", "raw", "dd", "bin", "iso"] },
        { name: "All files", extensions: ["*"] }
      ]
    };
    const result = window
      ? await dialog.showOpenDialog(window, options)
      : await dialog.showOpenDialog(options);
    return DialogPathResultSchema.parse({
      path: result.canceled ? null : (result.filePaths[0] ?? null)
    });
  });

  handle(IPC_CHANNELS.dialogSaveFile, DialogSaveFileInputSchema, async (input) => {
    const window = getWindow();
    const options: Electron.SaveDialogOptions = {
      title: input?.title ?? "Save disk image as",
      defaultPath: input?.defaultPath,
      properties: ["createDirectory", "showOverwriteConfirmation"]
    };
    const result = window
      ? await dialog.showSaveDialog(window, options)
      : await dialog.showSaveDialog(options);
    return DialogPathResultSchema.parse({
      path: result.canceled ? null : (result.filePath ?? null)
    });
  });
}

export function unregisterIpcHandlers(): void {
  for (const channel of Object.values(IPC_CHANNELS)) {
    if (channel === IPC_CHANNELS.engineEvent) continue;
    ipcMain.removeHandler(channel);
  }
}
