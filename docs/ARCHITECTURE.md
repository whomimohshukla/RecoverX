# Architecture

RecoverX is split into an Electron desktop shell (`desktop/`) and a native Rust Cargo workspace (`native/`). The desktop shell never touches devices directly; all storage access goes through the native engine process over a validated NDJSON stdio protocol.

## Process and trust boundaries

```
┌────────────────────────────────────────────────────────────────┐
│ Electron renderer (sandboxed, no Node integration)             │
│ React + Tailwind + Radix + Framer Motion + Zustand + Query     │
│ window.recoverx  (contextBridge, whitelisted methods only)     │
└──────────────────────────┬─────────────────────────────────────┘
                           │ validated IPC channels
┌──────────────────────────▼─────────────────────────────────────┐
│ Electron main process                                          │
│ - sender/frame origin validation                               │
│ - Zod request + response validation                            │
│ - EngineClient (spawn, NDJSON, timeouts, restart, errors)      │
│ - CSP, permission denial, navigation blocking                  │
│ - native directory / save-file dialogs                         │
└──────────────────────────┬─────────────────────────────────────┘
                           │ stdio NDJSON (no network)
┌──────────────────────────▼─────────────────────────────────────┐
│ recoverx-engine (Rust, local child process)                    │
│ recoverx-core types/traits/safety                              │
│ recoverx-platform: Linux sysfs/procfs/SMART | Windows FFI      │
│ recoverx-recovery: partitions, filesystems, carver, exporter,  │
│                    imager                                      │
└──────────────────────────┬─────────────────────────────────────┘
                           │ strictly read-only handles
                    Physical disks / volumes
```

### Renderer security

- `contextIsolation: true`, `sandbox: true`, `nodeIntegration: false`, `nodeIntegrationInWorker: false`, `nodeIntegrationInSubFrames: false`, `webviewTag: false`, `webSecurity: true`.
- Preload (`electron/preload.ts`) imports only `electron` at runtime so it works inside Electron's sandbox; it exposes `window.recoverx` with fixed methods. Channel names are mirrored literally and kept in sync with `shared/ipc.ts` by a test.
- Navigation, new windows, drag-and-drop navigation and webview attachment are blocked. Session permission requests are denied.
- A strict CSP is injected via `onHeadersReceived`; the Vite dev origin is only allowed when `VITE_DEV_SERVER_URL` is a loopback HTTP origin. Previews are delivered as data URIs and permitted only via `img-src 'self' data:` and `media-src 'self' data:`. Production `script-src` stays `'self'`; development additionally allows `'unsafe-inline'` solely for Vite's React refresh preamble on the loopback dev origin.
- IPC handlers verify the sender is the main window's webContents and that its frame URL is the packaged `dist/index.html` (or the loopback dev server). Inputs and outputs are parsed with Zod. Native dialogs are invoked only in the main process and return a nullable path.

### Engine lifecycle

- `EngineClient` resolves the binary from `RECOVERX_ENGINE_PATH`, packaged `process.resourcesPath/bin`, or development `native/target/{release,debug}`.
- Spawns `recoverx-engine serve` with piped stdio and no shell.
- Performs an `engine.info` handshake and checks `protocolVersion === 1`.
- Rejects pending requests on timeout, abort, process exit or crash; tracks status (`stopped | starting | ready | error`) and forwards status/events to the renderer over a single event channel.
- Accepts stdout lines up to 64 MiB (needed for base64 previews up to 8 MiB).
- Stops gracefully on app quit by closing stdin and killing the child after a short timeout.

### Operation model

Long-running operations (`scan.start`, `recovery.export`, `imaging.start`) return an `operationId` immediately and run as background tasks inside the engine:

- Fast methods write their responses in request order. Background tasks share a serialized stdout sink.
- Start requests are *gated*: the success response is queued on stdout before the task begins emitting progress, so the renderer can always associate the first event with the operation id (the renderer additionally buffers events by `requestId` before the invoke resolves).
- Progress is emitted as `operation.progress` events with `requestId = operationId` and a `ScanProgress` payload.
- Terminal events are `scan.completed` (ScanResult), `recovery.completed` (RecoveryReport), `imaging.completed` (ImageReport), and `operation.failed` (structured EngineErrorPayload).
- `operations.cancel` flips the shared cancellation flag checked cooperatively by scanners, carver, exporter and imager. Cancelled scans/exports/imagers return their partial/real result or a `OPERATION_CANCELLED` error.
- Scan sessions are kept in engine memory keyed by `scanId` (max 8; oldest evicted). They store the device, target reader path/size and recoverable files (including hidden extents/inline data) so `recovery.preview` and `recovery.export` can re-open the source read-only without trusting renderer-supplied offsets.

## Native workspace

### `recoverx-core`

- `device.rs` — canonical camelCase serde types: `Device`, `PartitionInfo`, `FileSystemInfo`, `AccessState`, `Platform`, `DeviceKind`.
- `protocol.rs` — `PROTOCOL_VERSION`, `EngineInfo`, `EngineCapabilities`, device/partition/filesystem/scan/preview/export/imaging/SMART request and response types. `EngineCapabilities::foundation()` truthfully reports all wired features as `true`.
- `error.rs` — `RecoverxError` and serializable `EngineErrorPayload` (`code`, `message`, optional `details`, `recoverable`), including `OPERATION_CANCELLED` and `PREVIEW_UNAVAILABLE`.
- `safety.rs` — `validate_destination` and `verify_destination_writable`.
- `cancel.rs` — `ScanControl` trait and `BasicScanControl` for progress/cancellation contracts.
- `modules/*` — typed contracts for all 10 modules:
  `device_manager`, `block_reader`, `filesystem_detector`, `partition_scanner`, `quick_scanner`, `deep_scanner`, `signature_scanner`, `recovery_exporter`, `disk_imager`, `smart_monitor`.

### `recoverx-platform`

- Only the host module is compiled (`#[cfg(target_os = "linux")]` / `windows`).
- **Linux (`linux.rs`)**: parses `/sys/class/block`, `/proc/self/mountinfo`, `/run/udev/data`, resolves `/dev/block/<major>:<minor>` with `/dev/<name>` fallback, filters virtual devices, detects the system disk, probes read-only access, and implements positioned `pread`-based `LinuxBlockReader`. SMART is read with `smartctl -j -a` (read-only query, never self-tests); the JSON parser is unit-tested against ATA, NVMe, permission-denied/error and failing fixtures. Tests run against synthetic sysfs/procfs fixtures, proving paths are not hardcoded to `/dev/sdX`.
- **Windows (`windows.rs`)**: all `unsafe` Win32 FFI is isolated in this file, with per-call `SAFETY:` comments. Uses SetupAPI `GUID_DEVINTERFACE_DISK` enumeration, `IOCTL_STORAGE_GET_DEVICE_NUMBER`, `IOCTL_DISK_GET_LENGTH_INFO`, `IOCTL_DISK_GET_DRIVE_GEOMETRY`, `IOCTL_STORAGE_QUERY_PROPERTY` (device + access alignment descriptors), `FindFirstVolumeW`/`FindNextVolumeW`, `GetVolumeInformationW`, `GetVolumePathNamesForVolumeNameW`, `IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS`, `GetWindowsDirectoryW`, and token elevation. Read access uses `CreateFileW` with `GENERIC_READ` only and `FileExt::seek_read`. SMART uses read-only `IOCTL_STORAGE_PREDICT_FAILURE` and `StorageDeviceTemperatureProperty`. This target is compile-checked with `cargo check --target x86_64-pc-windows-gnu --all-targets` but not yet runtime-tested on Windows.
- `lib.rs` exposes factories: `create_device_manager()`, `create_smart_monitor()`, `open_path_read_only()`, `is_elevated()`.

### `recoverx-recovery`

- `partition.rs` — `MbrGptScanner` reads MBR (including extended partitions) and GPT partition tables from raw media.
- `filesystem.rs` — `OnDiskFileSystemDetector` recognizes FAT12/16/32, exFAT, NTFS and ext2/3/4 boot/superblock structures and returns label/UUID/mount-point-independent info.
- `fat.rs`, `exfat.rs`, `ntfs.rs`, `ext.rs` — metadata scanners producing recoverable entries with extents.
  - FAT: boot sector, FAT tables, directory entries (LFN + 8.3), deleted entries.
  - exFAT: boot sector, allocation bitmap, directory entry sets, deleted entries.
  - NTFS: boot sector, MFT records, data runs, resident data, deletion flags, `$Bitmap`.
  - ext2/3/4: superblock, inodes, extent trees/indirect blocks, orphan deleted inodes.
- `carver.rs` — magic-based carver for JPEG, PNG, GIF, PDF, ZIP, SQLite and MP4/MOV with structural validation (`Conservative`/`Validated`), progress reporting and cancellation. QuickTime `qt  ` files are emitted as `.mov`; ISO-BMFF box parsing stops cleanly at trailing zero padding. `carve_detailed` returns measured byte/cancel stats.
- `scan.rs` — `QuickScannerImpl` (metadata scan, whole-disk partition walk when a partition table is present) and `DeepScannerImpl` (metadata scan followed by validated carving).
- `exporter.rs` — `SafeRecoveryExporter::export_with_control`: destination validation, path sanitization, temp write, SHA-256 verify, re-read, overwrite control, per-file report, cancellation.
- `imager.rs` — `ReadOnlyDiskImager`: streams blocks to `.partial`, zero-fills and records bad blocks in `.badblocks.txt`, optional full hash verification, atomic rename, cancellation, never overwrites.
- `tests/real_images.rs` — integration tests against real `mkfs.ext4`/`debugfs`, `mkfs.ntfs`/`ntfscp`, `mkfs.vfat` images, a synthetic exFAT image, and malformed/zero/truncated images.

### `recoverx-engine`

Tokio async stdio server plus CLI modes:

- `recoverx-engine serve` — NDJSON loop; dispatches fast methods sequentially and starts gated background tasks for long operations; maintains cancellation registry, scan sessions and opened disk-image devices (`images.open`, merged into `devices.list` and resolved by `devices.get` for scans, preview, export and imaging).
- `recoverx-engine info` — pretty JSON engine info.
- `recoverx-engine devices` — pretty JSON device list.
- `recoverx-engine --version | --help`.

## Renderer

- `src/components/ui/*` — shadcn-style primitives built on Radix (Button, Badge, Card, Dialog, Tooltip, Progress, Separator, Skeleton).
- `src/components/layout/*` — sidebar navigation, topbar with engine/elevation indicators and refresh.
- `src/components/dashboard/*` — hero, stats, safety banner, permission notice, engine error card, device card, device detail dialog, recovery guide dialog.
- `src/components/SourceSelector.tsx`, `ErrorNotice.tsx` — shared source picker with disk-image badge, access/system-disk warnings and structured error display. Recovery and Disk Imaging pages include **Open disk image** (native file dialog → `images.open`) for testing against image files without physical media.
- `src/components/recovery/*` — virtualized results table and real-byte preview dialog (images, UTF-8 text, hex fallback).
- `src/pages/*` — Overview, Drives, Recovery, Disk Imaging, SMART Health, Settings.
- `src/lib/recoverx.ts` — typed wrapper over `window.recoverx` converting IPC envelopes into `RecoverxApiError`.
- `src/lib/queries.ts` — TanStack Query hooks for devices, probing, scan/export/imaging/cancel, preview, SMART and dialogs. Operation starts call `ensureOperation(operationId)`.
- `src/lib/preview.ts` — base64 decoding, UTF-8 text clipping, hex dump and data-URI helpers.
- `src/stores/app-store.ts` — Zustand UI state (active view, selected device, drive filters).
- `src/stores/operation-store.ts` — event-fed operation state keyed by operation id (`useOperation` via `useSyncExternalStore`), buffering events that arrive before the start call resolves, validating payloads with Zod, and ignoring malformed or late events.

No fake scan results, progress, devices or health values are produced. Capability flags from the engine gate the UI; unavailable operations are disabled.

## Data flow for a scan and export

1. Renderer calls `recoverxApi.startScan(input)` → preload `window.recoverx.scans.start(input)`.
2. Main IPC validates the input with `ScanStartInputSchema`, calls `engine.request("scan.start", input)` with a 30s start timeout, validates `{operationId}`, and returns it.
3. Engine validates params, resolves the target device/partition, opens the source read-only, registers the operation, queues the response, then runs the scan in a blocking task.
4. Engine emits `operation.progress` events and finally `scan.completed` (or `operation.failed`); `App.tsx` forwards every engine event to `ingestEngineEvent`.
5. Renderer `RecoveryPage` reads live progress/terminal state via `useOperation(operationId)` and renders the actual files.
6. Preview calls `recovery.preview`; the engine re-opens the source read-only and returns real bytes.
7. Export calls `recovery.export`; the engine validates the destination against the source device and mounts, writes temp files, verifies SHA-256, and emits a `RecoveryReport`.
