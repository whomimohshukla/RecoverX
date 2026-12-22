import { z } from "zod";

/**
 * Shared, validated contracts between the Electron main process, the preload
 * bridge, the renderer and the Rust engine NDJSON protocol.
 *
 * Keep field names in sync with `native/crates/recoverx-core/src/device.rs`
 * and `native/crates/recoverx-core/src/protocol.rs` (serde camelCase).
 */

export const PROTOCOL_VERSION = 1;

export const PlatformSchema = z.enum(["windows", "linux", "unsupported"]);
export type Platform = z.infer<typeof PlatformSchema>;

export const AccessStateSchema = z.object({
  readable: z.boolean(),
  requiresElevation: z.boolean(),
  code: z.string().min(1),
  message: z.string().min(1)
});
export type AccessState = z.infer<typeof AccessStateSchema>;

export const FileSystemInfoSchema = z.object({
  type: z.string().min(1),
  label: z.string().nullable(),
  uuid: z.string().nullable(),
  mountPoints: z.array(z.string())
});
export type FileSystemInfo = z.infer<typeof FileSystemInfoSchema>;

export const PartitionInfoSchema = z.object({
  id: z.string().min(1),
  name: z.string().min(1),
  path: z.string().min(1),
  number: z.number().int().nullable(),
  offsetBytes: z.number().int().nonnegative().nullable(),
  sizeBytes: z.number().int().nonnegative(),
  removable: z.boolean(),
  readOnly: z.boolean(),
  filesystem: FileSystemInfoSchema.nullable(),
  mountPoints: z.array(z.string()),
  access: AccessStateSchema
});
export type PartitionInfo = z.infer<typeof PartitionInfoSchema>;

export const DeviceSchema = z.object({
  id: z.string().min(1),
  name: z.string().min(1),
  path: z.string().min(1),
  kind: z.enum(["disk", "volume"]),
  bus: z.string().min(1),
  vendor: z.string().nullable(),
  model: z.string().nullable(),
  serial: z.string().nullable(),
  sizeBytes: z.number().int().nonnegative(),
  logicalSectorSize: z.number().int().positive().nullable(),
  physicalSectorSize: z.number().int().positive().nullable(),
  removable: z.boolean(),
  readOnly: z.boolean(),
  systemDisk: z.boolean(),
  filesystem: FileSystemInfoSchema.nullable(),
  mountPoints: z.array(z.string()),
  access: AccessStateSchema,
  partitions: z.array(PartitionInfoSchema)
});
export type Device = z.infer<typeof DeviceSchema>;

export const EngineCapabilitiesSchema = z.object({
  deviceDiscovery: z.boolean(),
  readOnlyBlockAccess: z.boolean(),
  filesystemMetadata: z.boolean(),
  quickScan: z.boolean(),
  deepScan: z.boolean(),
  signatureScan: z.boolean(),
  recoveryExport: z.boolean(),
  diskImaging: z.boolean(),
  smartMonitor: z.boolean()
});
export type EngineCapabilities = z.infer<typeof EngineCapabilitiesSchema>;

export const EngineInfoSchema = z.object({
  name: z.string().min(1),
  version: z.string().min(1),
  protocolVersion: z.number().int().positive(),
  platform: PlatformSchema,
  arch: z.string().min(1),
  elevated: z.boolean(),
  capabilities: EngineCapabilitiesSchema
});
export type EngineInfo = z.infer<typeof EngineInfoSchema>;

export const DeviceListResponseSchema = z.object({
  devices: z.array(DeviceSchema),
  platform: PlatformSchema
});
export type DeviceListResponse = z.infer<typeof DeviceListResponseSchema>;

export const EngineErrorPayloadSchema = z.object({
  code: z.string().min(1),
  message: z.string().min(1),
  details: z.unknown().optional(),
  recoverable: z.boolean().optional()
});
export type EngineErrorPayload = z.infer<typeof EngineErrorPayloadSchema>;

export const EngineStatusSchema = z.object({
  state: z.enum(["stopped", "starting", "ready", "error"]),
  info: EngineInfoSchema.nullable(),
  error: EngineErrorPayloadSchema.nullable(),
  enginePath: z.string().nullable()
});
export type EngineStatus = z.infer<typeof EngineStatusSchema>;

export const EngineEventSchema = z.object({
  type: z.string().min(1),
  requestId: z.string().nullable().optional(),
  payload: z.unknown().optional()
});
export type EngineEvent = z.infer<typeof EngineEventSchema>;

export const AppInfoSchema = z.object({
  name: z.string().min(1),
  version: z.string().min(1),
  platform: PlatformSchema,
  arch: z.string().min(1),
  isPackaged: z.boolean(),
  electronVersion: z.string().min(1),
  engineStatus: EngineStatusSchema
});
export type AppInfo = z.infer<typeof AppInfoSchema>;

export const DeviceIdInputSchema = z.object({
  id: z.string().min(1).max(256).regex(/^[A-Za-z0-9:_.\-]+$/)
});
export type DeviceIdInput = z.infer<typeof DeviceIdInputSchema>;

export const EmptyInputSchema = z.undefined().or(z.object({}).strict());

export const EngineInfoParamsSchema = z.object({}).strict();
export const DeviceListParamsSchema = z.object({}).strict();
export const DeviceGetParamsSchema = DeviceIdInputSchema;

export const PartitionSchemeSchema = z.enum(["mbr", "gpt", "unknown"]);
export type PartitionScheme = z.infer<typeof PartitionSchemeSchema>;

export const PartitionEntrySchema = z.object({
  number: z.number().int().positive(),
  offsetBytes: z.number().int().nonnegative(),
  sizeBytes: z.number().int().nonnegative(),
  typeId: z.string().min(1),
  name: z.string().nullable()
});
export type PartitionEntry = z.infer<typeof PartitionEntrySchema>;

export const PartitionTableSchema = z.object({
  scheme: PartitionSchemeSchema,
  entries: z.array(PartitionEntrySchema)
});
export type PartitionTable = z.infer<typeof PartitionTableSchema>;

export const FilesystemDetectInputSchema = z
  .object({
    deviceId: DeviceIdInputSchema.shape.id,
    partitionId: DeviceIdInputSchema.shape.id.nullable().optional()
  })
  .strict();
export type FilesystemDetectInput = z.infer<typeof FilesystemDetectInputSchema>;

export const FilesystemDetectionSchema = z.object({
  filesystem: FileSystemInfoSchema.nullable()
});
export type FilesystemDetection = z.infer<typeof FilesystemDetectionSchema>;

export const ScanModeSchema = z.enum(["quick", "deep", "signature"]);
export type ScanMode = z.infer<typeof ScanModeSchema>;

export const CarvingModeSchema = z.enum(["conservative", "validated"]);
export type CarvingMode = z.infer<typeof CarvingModeSchema>;

export const ScanStartInputSchema = z
  .object({
    deviceId: DeviceIdInputSchema.shape.id,
    partitionId: DeviceIdInputSchema.shape.id.nullable().optional(),
    mode: ScanModeSchema,
    includeDirectories: z.boolean().optional(),
    carvingMode: CarvingModeSchema.optional(),
    maxFileSizeBytes: z.number().int().positive().nullable().optional()
  })
  .strict();
export type ScanStartInput = z.infer<typeof ScanStartInputSchema>;

export const OperationStartedSchema = z.object({
  operationId: z.string().min(1)
});
export type OperationStarted = z.infer<typeof OperationStartedSchema>;

export const OperationCancelInputSchema = z
  .object({
    operationId: z.string().min(1).max(256).regex(/^[A-Za-z0-9:_.\-]+$/)
  })
  .strict();
export type OperationCancelInput = z.infer<typeof OperationCancelInputSchema>;

export const OperationCancelResultSchema = z.object({
  cancelling: z.boolean()
});
export type OperationCancelResult = z.infer<typeof OperationCancelResultSchema>;

export const ScanStageSchema = z.enum([
  "initializing",
  "locating_file_system",
  "parsing_file_system",
  "enumerating_entries",
  "carving_signatures",
  "imaging",
  "verifying",
  "exporting",
  "completed",
  "cancelled"
]);
export type ScanStage = z.infer<typeof ScanStageSchema>;

export const ScanProgressSchema = z.object({
  stage: ScanStageSchema,
  bytesProcessed: z.number().int().nonnegative(),
  totalBytes: z.number().int().nonnegative(),
  filesFound: z.number().int().nonnegative(),
  elapsedMs: z.number().int().nonnegative()
});
export type ScanProgress = z.infer<typeof ScanProgressSchema>;

export const FileKindSchema = z.enum(["document", "image", "video", "audio", "archive", "other", "unknown"]);
export type FileKind = z.infer<typeof FileKindSchema>;

export const RecoverabilitySchema = z.enum(["excellent", "good", "partial", "overwritten"]);
export type Recoverability = z.infer<typeof RecoverabilitySchema>;

export const RecoverableFileSchema = z.object({
  id: z.string().min(1),
  name: z.string().min(1),
  originalPath: z.string().nullable(),
  sizeBytes: z.number().int().nonnegative(),
  kind: FileKindSchema,
  recoverability: RecoverabilitySchema,
  sourceOffset: z.number().int().nonnegative().nullable(),
  deleted: z.boolean(),
  previewAvailable: z.boolean()
});
export type RecoverableFile = z.infer<typeof RecoverableFileSchema>;

export const ScanResultSchema = z.object({
  scanId: z.string().min(1),
  deviceId: z.string().min(1),
  files: z.array(RecoverableFileSchema),
  cancelled: z.boolean(),
  bytesScanned: z.number().int().nonnegative(),
  elapsedMs: z.number().int().nonnegative()
});
export type ScanResult = z.infer<typeof ScanResultSchema>;

export const RecoveryPreviewInputSchema = z
  .object({
    scanId: z.string().min(1).max(256),
    fileId: z.string().min(1).max(256),
    maxBytes: z.number().int().positive().max(8 * 1024 * 1024).optional()
  })
  .strict();
export type RecoveryPreviewInput = z.infer<typeof RecoveryPreviewInputSchema>;

export const RecoveryPreviewSchema = z.object({
  scanId: z.string().min(1),
  fileId: z.string().min(1),
  name: z.string().min(1),
  kind: FileKindSchema,
  sizeBytes: z.number().int().nonnegative(),
  mimeType: z.string().min(1),
  encoding: z.literal("base64"),
  dataBase64: z.string(),
  bytesReturned: z.number().int().nonnegative(),
  truncated: z.boolean()
});
export type RecoveryPreview = z.infer<typeof RecoveryPreviewSchema>;

export const RecoveryExportInputSchema = z
  .object({
    scanId: z.string().min(1).max(256),
    fileIds: z.array(z.string().min(1).max(256)).min(1).max(100_000),
    destination: z.string().min(1).max(4096),
    preserveDirectoryStructure: z.boolean().optional(),
    overwriteExisting: z.boolean().optional()
  })
  .strict();
export type RecoveryExportInput = z.infer<typeof RecoveryExportInputSchema>;

export const RecoveryItemReportSchema = z.object({
  fileId: z.string().min(1),
  destination: z.string().min(1),
  bytesWritten: z.number().int().nonnegative(),
  verifiedSha256: z.string().nullable(),
  success: z.boolean(),
  error: z.string().nullable()
});
export type RecoveryItemReport = z.infer<typeof RecoveryItemReportSchema>;

export const RecoveryReportSchema = z.object({
  destination: z.string().min(1),
  requested: z.number().int().nonnegative(),
  recovered: z.number().int().nonnegative(),
  failed: z.number().int().nonnegative(),
  items: z.array(RecoveryItemReportSchema)
});
export type RecoveryReport = z.infer<typeof RecoveryReportSchema>;

export const ImagingStartInputSchema = z
  .object({
    deviceId: DeviceIdInputSchema.shape.id,
    partitionId: DeviceIdInputSchema.shape.id.nullable().optional(),
    destination: z.string().min(1).max(4096),
    blockSize: z.number().int().positive().max(16 * 1024 * 1024).optional(),
    verifyAfterWrite: z.boolean().optional()
  })
  .strict();
export type ImagingStartInput = z.infer<typeof ImagingStartInputSchema>;

export const ImageReportSchema = z.object({
  destination: z.string().min(1),
  bytesWritten: z.number().int().nonnegative(),
  badSectors: z.number().int().nonnegative(),
  mapFile: z.string().nullable(),
  verified: z.boolean(),
  cancelled: z.boolean()
});
export type ImageReport = z.infer<typeof ImageReportSchema>;

export const SmartHealthSchema = z.enum(["healthy", "warning", "failing", "unknown"]);
export type SmartHealth = z.infer<typeof SmartHealthSchema>;

export const SmartAttributeSchema = z.object({
  id: z.number().int().nonnegative().max(255),
  name: z.string().min(1),
  rawValue: z.number().int().nonnegative(),
  worst: z.number().int().nonnegative().max(255),
  threshold: z.number().int().nonnegative().max(255),
  failing: z.boolean()
});
export type SmartAttribute = z.infer<typeof SmartAttributeSchema>;

export const SmartReportSchema = z.object({
  deviceId: z.string().min(1),
  health: SmartHealthSchema,
  temperatureCelsius: z.number().int().nonnegative().nullable(),
  powerOnHours: z.number().int().nonnegative().nullable(),
  attributes: z.array(SmartAttributeSchema),
  note: z.string().nullable()
});
export type SmartReport = z.infer<typeof SmartReportSchema>;

export const DeviceIdRequestSchema = z
  .object({
    deviceId: DeviceIdInputSchema.shape.id
  })
  .strict();
export type DeviceIdRequest = z.infer<typeof DeviceIdRequestSchema>;

export const OpenImageInputSchema = z
  .object({
    path: z.string().min(1).max(4096)
  })
  .strict();
export type OpenImageInput = z.infer<typeof OpenImageInputSchema>;

export const DialogDirectoryInputSchema = z
  .object({
    title: z.string().min(1).max(120).optional()
  })
  .strict()
  .optional();
export type DialogDirectoryInput = z.infer<typeof DialogDirectoryInputSchema>;

export const DialogOpenFileInputSchema = z
  .object({
    title: z.string().min(1).max(120).optional()
  })
  .strict()
  .optional();
export type DialogOpenFileInput = z.infer<typeof DialogOpenFileInputSchema>;

export const DialogSaveFileInputSchema = z
  .object({
    title: z.string().min(1).max(120).optional(),
    defaultPath: z.string().max(4096).optional()
  })
  .strict()
  .optional();
export type DialogSaveFileInput = z.infer<typeof DialogSaveFileInputSchema>;

export const DialogPathResultSchema = z.object({
  path: z.string().min(1).nullable()
});
export type DialogPathResult = z.infer<typeof DialogPathResultSchema>;

export type EngineMethod =
  | "engine.info"
  | "devices.list"
  | "devices.get"
  | "images.open"
  | "partitions.scan"
  | "filesystems.detect"
  | "scan.start"
  | "operations.cancel"
  | "recovery.preview"
  | "recovery.export"
  | "imaging.start"
  | "smart.query";

export interface EngineRequest<P = unknown> {
  id: string;
  method: EngineMethod | string;
  params: P;
}

export interface EngineSuccessResponse {
  id: string;
  result: unknown;
}

export interface EngineErrorResponse {
  id: string;
  error: EngineErrorPayload;
}

export interface EngineEventMessage {
  event: {
    type: string;
    requestId?: string | null;
    payload?: unknown;
  };
}

export type EngineMessage =
  | EngineSuccessResponse
  | EngineErrorResponse
  | EngineEventMessage;

export const EngineMessageSchema = z.union([
  z.object({ id: z.string(), result: z.unknown() }),
  z.object({ id: z.string(), error: EngineErrorPayloadSchema }),
  z.object({ event: EngineEventSchema })
]);

/** Human-readable labels for engine error codes surfaced in the UI. */
export const ENGINE_ERROR_COPY: Record<string, { title: string; hint: string }> = {
  ENGINE_NOT_FOUND: {
    title: "Native engine not found",
    hint: "Build the Rust engine with `npm run native:build` or run the packaged RecoverX installer."
  },
  ENGINE_START_FAILED: {
    title: "Native engine failed to start",
    hint: "Check that the recoverx-engine binary is executable and compatible with this operating system."
  },
  ENGINE_TIMEOUT: {
    title: "Native engine did not respond",
    hint: "The engine may be busy or blocked by a device driver. Retry the request."
  },
  ENGINE_CRASHED: {
    title: "Native engine stopped unexpectedly",
    hint: "Restart the engine from the engine status card. No source drive changes were made."
  },
  PERMISSION_DENIED: {
    title: "Administrator permission required",
    hint: "Restart RecoverX with elevated privileges to read raw disk devices."
  },
  DEVICE_NOT_FOUND: {
    title: "Device is no longer connected",
    hint: "Reconnect the drive and refresh the device list."
  },
  DEVICE_DISCONNECTED: {
    title: "Device disconnected during the operation",
    hint: "Reconnect the drive and check any data that was already recovered or imaged."
  },
  DESTINATION_REJECTED: {
    title: "Destination rejected by the safety check",
    hint: "Choose a directory outside every mount point of the source drive, or a different physical drive."
  },
  OPERATION_CANCELLED: {
    title: "Operation cancelled",
    hint: "The source was only ever read. You can start a new operation whenever you are ready."
  },
  PREVIEW_UNAVAILABLE: {
    title: "Preview unavailable",
    hint: "The scan session may have expired or the file has no recoverable data extents. Run the scan again."
  },
  INVALID_ARGUMENT: {
    title: "Invalid request",
    hint: "Check the selected drive, partition and destination, then try again."
  },
  NOT_IMPLEMENTED: {
    title: "Not available in this build",
    hint: "This capability is scheduled for a later implementation stage."
  }
};
