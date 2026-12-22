# Engine Protocol (v1)

Transport: newline-delimited JSON (NDJSON) over the child process's stdin/stdout. One JSON object per line, UTF-8. **stdout is protocol-only**; logs and diagnostics go to stderr. The protocol version is `1` (`PROTOCOL_VERSION` in `recoverx-core/src/protocol.rs` and `desktop/shared/contracts.ts`).

## Request

```json
{"id":"<unique-string>","method":"devices.list","params":{}}
```

- `id` — request identifier chosen by the desktop client (UUID).
- `method` — string method name.
- `params` — JSON value; missing defaults to `null`.

## Response

Success:

```json
{"id":"<same-id>","result":{ ... }}
```

Error:

```json
{
  "id": "<same-id>",
  "error": {
    "code": "DEVICE_NOT_FOUND",
    "message": "Device not found: windows:disk:9",
    "recoverable": false
  }
}
```

`details` is omitted when absent. `recoverable` indicates whether retrying or refreshing may help. Fast methods respond in request order.

## Events

Events are unsolicited server-pushed lines. All long-running operations emit events keyed by the operation id:

```json
{
  "event": {
    "type": "operation.progress",
    "requestId": "<operation-id>",
    "payload": {
      "stage": "enumerating_entries",
      "bytesProcessed": 1024,
      "totalBytes": 4096,
      "filesFound": 2,
      "elapsedMs": 50
    }
  }
}
```

Event types:

| Type | `payload` | Meaning |
| --- | --- | --- |
| `operation.progress` | `ScanProgress` | Stage, bytes processed/total, files found, elapsed ms. Stages: `initializing`, `locating_file_system`, `parsing_file_system`, `enumerating_entries`, `carving_signatures`, `imaging`, `verifying`, `exporting`, `completed`, `cancelled`. |
| `scan.completed` | `ScanResult` | Scan finished (complete or cancelled with partial result). Creates the scan session used by preview/export. |
| `recovery.completed` | `RecoveryReport` | Export finished with per-file outcomes. |
| `imaging.completed` | `ImageReport` | Imaging finished. |
| `operation.failed` | `EngineErrorPayload` | A background operation failed structurally. |

Start requests are **gated**: the `{operationId}` response is queued on stdout before the background task begins emitting events. The renderer additionally buffers events by `requestId` so it tolerates events arriving before the invoke resolves. `EngineClient` validates and forwards events to the renderer under `recoverx:engine:event`; the desktop shell also synthesizes `engine.status` events from status changes.

## Methods (implemented)

### `engine.info`

Params: `{}`

Result (`EngineInfo`):

```json
{
  "name": "RecoverX Native Engine",
  "version": "0.1.0",
  "protocolVersion": 1,
  "platform": "linux",
  "arch": "x86_64",
  "elevated": false,
  "capabilities": {
    "deviceDiscovery": true,
    "readOnlyBlockAccess": true,
    "filesystemMetadata": true,
    "quickScan": true,
    "deepScan": true,
    "signatureScan": true,
    "recoveryExport": true,
    "diskImaging": true,
    "smartMonitor": true
  }
}
```

### `devices.list`

Params: `{}`

Result:

```json
{
  "platform": "linux",
  "devices": [
    {
      "id": "linux:disk:sda",
      "name": "sda",
      "path": "/dev/sda",
      "kind": "disk",
      "bus": "sata",
      "vendor": "ATA",
      "model": "Example SSD",
      "serial": "SN-001",
      "sizeBytes": 512110190592,
      "logicalSectorSize": 512,
      "physicalSectorSize": 4096,
      "removable": false,
      "readOnly": false,
      "systemDisk": true,
      "filesystem": null,
      "mountPoints": [],
      "access": {
        "readable": false,
        "requiresElevation": true,
        "code": "permission_denied",
        "message": "Elevated privileges are required to open /dev/sda read-only"
      },
      "partitions": [
        {
          "id": "linux:part:sda1",
          "name": "sda1",
          "path": "/dev/sda1",
          "number": 1,
          "offsetBytes": 1048576,
          "sizeBytes": 536870912,
          "removable": false,
          "readOnly": false,
          "filesystem": {
            "type": "vfat",
            "label": "EFI",
            "uuid": "ABCD-1234",
            "mountPoints": ["/boot/efi"]
          },
          "mountPoints": ["/boot/efi"],
          "access": { "readable": false, "requiresElevation": true, "code": "permission_denied", "message": "..." }
        }
      ]
    }
  ]
}
```

Device IDs use the character set `[A-Za-z0-9:_.-]` and are validated before reaching the engine:

- Linux disk: `linux:disk:<kernel-name>` (e.g. `linux:disk:sda`, `linux:disk:nvme0n1`); partition: `linux:part:<kernel-name>` (e.g. `linux:part:sda1`). Device paths resolve to `/dev/block/<major>:<minor>` when present, otherwise `/dev/<name>`.
- Windows disk: `windows:disk:<n>`; volume/partition: `windows:volume:<normalized-guid>`

### `devices.get`

Params: `{"id":"linux:disk:sda"}`

Result: a single `Device` object, or a structured error (`DEVICE_NOT_FOUND`, `INVALID_ARGUMENT`).

### `images.open`

Params: `{"path":"/tmp/recoverx-demo/disk.img"}`

Opens a regular disk-image file read-only (resolved with `canonicalize`), rejects directories/missing/empty files and files over the path length limit, probes that it can be opened read-only, and exposes it as a `Device` with `bus: "image"`, `readOnly: true`, `kind: "disk"`, `systemDisk: false`, and a stable id `image:disk:<16-hex-fnv1a>`. Opened images remain available in `devices.list` and through `devices.get`, `partitions.scan`, `filesystems.detect`, `scan.start`, preview, export and imaging until the engine process exits. Re-opening the same canonical path reuses the same device id.

Result: a `Device` object.

### `partitions.scan`

Params: `{"deviceId":"linux:disk:sda"}`

Opens the whole device read-only and parses MBR/GPT directly from raw media.

Result (`PartitionTable`):

```json
{
  "scheme": "gpt",
  "entries": [
    {
      "number": 1,
      "offsetBytes": 1048576,
      "sizeBytes": 536870912,
      "typeId": "EF00",
      "name": "EFI System"
    }
  ]
}
```

`scheme` is `mbr`, `gpt` or `unknown`. Errors when the device cannot be opened (`PERMISSION_DENIED`) propagate structurally.

### `filesystems.detect`

Params: `{"deviceId":"linux:disk:sda","partitionId":"linux:part:sda1"}` (`partitionId` nullable/omitted for whole device)

Result:

```json
{
  "filesystem": {
    "type": "ntfs",
    "label": "Data",
    "uuid": "0123456789ABCDEF",
    "mountPoints": []
  }
}
```

`filesystem` is `null` when no supported on-disk signature is detected. Supported: FAT12/16/32, exFAT, NTFS, ext2/3/4. Mount points from raw detection are empty (the UI uses OS-reported mounts separately).

### `scan.start`

Params:

```json
{
  "deviceId": "linux:disk:sda",
  "partitionId": "linux:part:sda1",
  "mode": "quick",
  "includeDirectories": false,
  "carvingMode": "validated",
  "maxFileSizeBytes": null
}
```

- `mode`: `quick` | `deep` | `signature`.
- `includeDirectories`: optional, default `false` (ignored for signature mode).
- `carvingMode`: `conservative` | `validated`, default `validated` (used by deep/signature).
- `maxFileSizeBytes`: optional positive integer; default carving cap is 512 MiB.

Result: `{"operationId":"scan-123-0-..."}`

Emits `operation.progress` events and finally `scan.completed`:

```json
{
  "scanId": "scan-123-0-...",
  "deviceId": "linux:disk:sda",
  "files": [
    {
      "id": "0",
      "name": "photo.png",
      "originalPath": "/DCIM/photo.png",
      "sizeBytes": 20480,
      "kind": "image",
      "recoverability": "excellent",
      "sourceOffset": 4096,
      "deleted": true,
      "previewAvailable": true
    }
  ],
  "cancelled": false,
  "bytesScanned": 536870912,
  "elapsedMs": 842
}
```

File kind values: `document`, `image`, `video`, `audio`, `archive`, `other`, `unknown`. Recoverability values: `excellent`, `good`, `partial`, `overwritten`. Offset semantics: partition-target sessions use partition-relative extents; whole-disk scans produce absolute offsets.

### `operations.cancel`

Params: `{"operationId":"scan-123-0-..."}`

Result: `{"cancelling":true}` while the operation is active; `INVALID_ARGUMENT` if it already completed or is unknown. Cancellation is cooperative: scans/imaging return their partial/real result with `cancelled: true` (or `OPERATION_CANCELLED` where applicable).

### `recovery.preview`

Params:

```json
{"scanId":"scan-123-0-...","fileId":"0","maxBytes":524288}
```

`maxBytes` is optional; default 1 MiB, maximum 8 MiB. The engine re-opens the source read-only from the stored session and reads real bytes.

Result:

```json
{
  "scanId": "scan-123-0-...",
  "fileId": "0",
  "name": "photo.png",
  "kind": "image",
  "sizeBytes": 20480,
  "mimeType": "image/png",
  "encoding": "base64",
  "dataBase64": "iVBORw0KGgo...",
  "bytesReturned": 20480,
  "truncated": false
}
```

Unknown/expired sessions or files without recoverable extents return `PREVIEW_UNAVAILABLE`. MIME type is derived from the filename/kind; no content sniffing is required.

### `recovery.export`

Params:

```json
{
  "scanId": "scan-123-0-...",
  "fileIds": ["0"],
  "destination": "/mnt/backup/recovered",
  "preserveDirectoryStructure": true,
  "overwriteExisting": false
}
```

Validates the destination against the source device and all its mount points *before* starting (rejections return `DESTINATION_REJECTED` synchronously). Result: `{"operationId":"export-..."}`.

Emits `operation.progress` (stage `exporting`) and finally `recovery.completed`:

```json
{
  "destination": "/mnt/backup/recovered",
  "requested": 1,
  "recovered": 1,
  "failed": 0,
  "items": [
    {
      "fileId": "0",
      "destination": "/mnt/backup/recovered/DCIM/photo.png",
      "bytesWritten": 20480,
      "verifiedSha256": "…64 hex chars…",
      "success": true,
      "error": null
    }
  ]
}
```

Each file is written to a temporary path in the destination, re-read/verified by SHA-256, then finalized. Per-file failures are reported in `items` without aborting unrelated files; top-level failures emit `operation.failed`.

### `imaging.start`

Params:

```json
{
  "deviceId": "linux:disk:sda",
  "partitionId": null,
  "destination": "/mnt/backup/sda.img",
  "blockSize": 1048576,
  "verifyAfterWrite": true
}
```

- `destination` must include a filename in an existing writable directory outside the source device/mount points and must not already exist.
- `blockSize` must be a multiple of 512 between 512 and 16 MiB (default 1 MiB).
- `verifyAfterWrite` defaults to `true`.

Result: `{"operationId":"image-..."}`. Writes `<destination>.partial`, zero-fills unreadable blocks and lists them in `<destination>.badblocks.txt`, optionally verifies the full SHA-256, then renames to `<destination>` on success. Emits `operation.progress` (stages `imaging`, `verifying`) and finally `imaging.completed`:

```json
{
  "destination": "/mnt/backup/sda.img",
  "bytesWritten": 67108864,
  "badSectors": 0,
  "mapFile": null,
  "verified": true,
  "cancelled": false
}
```

### `smart.query`

Params: `{"deviceId":"linux:disk:sda"}`

Result (`SmartReport`):

```json
{
  "deviceId": "linux:disk:sda",
  "health": "warning",
  "temperatureCelsius": 41,
  "powerOnHours": 1200,
  "attributes": [
    { "id": 197, "name": "Current_Pending_Sector", "rawValue": 8, "worst": 99, "threshold": 0, "failing": true }
  ],
  "note": null
}
```

`health`: `healthy` | `warning` | `failing` | `unknown`. On Linux the engine runs `smartctl -j -a` read-only and parses ATA/NVMe output; failures, missing `smartctl`, permission errors or missing fields yield `unknown` with a real diagnostic in `note`. A failing drive status is never downgraded. On Windows read-only `IOCTL_STORAGE_PREDICT_FAILURE` and temperature property queries are used (compile-checked only).

## Error codes

| Code | Meaning | Recoverable |
| --- | --- | --- |
| `PERMISSION_DENIED` | Elevation/read access required | No |
| `DEVICE_NOT_FOUND` | Requested device id is not present | Yes |
| `DEVICE_DISCONNECTED` | Device vanished or failed during read | Yes |
| `INVALID_ARGUMENT` | Bad method params or unknown command | No |
| `UNSUPPORTED` | Platform or operation unsupported | No |
| `NOT_IMPLEMENTED` | Reserved; no current method returns this | No |
| `DESTINATION_REJECTED` | Recovery/image destination failed safety validation | No |
| `OPERATION_CANCELLED` | Operation was cancelled | Yes |
| `PREVIEW_UNAVAILABLE` | Scan session expired or file has no recoverable data | No |
| `IO_ERROR` | Low-level I/O failure with context | Yes |
| `PROTOCOL_ERROR` | Malformed request/response line | No |
| `ENGINE_ERROR` | Other engine error | No |

Engine server-level codes: `INVALID_JSON`, `INVALID_REQUEST`, `METHOD_NOT_FOUND`.

Desktop-only codes surfaced through the IPC envelope: `ENGINE_NOT_FOUND`, `ENGINE_START_FAILED`, `ENGINE_PROTOCOL_ERROR`, `ENGINE_PROTOCOL_MISMATCH`, `ENGINE_UNAVAILABLE`, `ENGINE_TIMEOUT`, `ENGINE_CRASHED`, `ENGINE_STOPPED`, `ENGINE_CANCELLED`, `INVALID_ENGINE_RESPONSE`, `INVALID_INPUT`, `UNTRUSTED_SENDER`, `IPC_ERROR`, `BRIDGE_UNAVAILABLE`.

## IPC envelope

Renderer IPC calls return:

```ts
type IpcResult<T> = { ok: true; value: T } | { ok: false; error: EngineErrorPayload };
```

Channel whitelist (`desktop/shared/ipc.ts`):

| Channel | Bridge method |
| --- | --- |
| `recoverx:app:info` | `app.getInfo()` |
| `recoverx:engine:status` | `engine.getStatus()` |
| `recoverx:engine:restart` | `engine.restart()` |
| `recoverx:engine:event` | `engine.onEvent(listener)` |
| `recoverx:devices:list` | `devices.list()` |
| `recoverx:devices:get` | `devices.get(id)` |
| `recoverx:images:open` | `devices.openImage(input)` |
| `recoverx:dialog:openFile` | `dialogs.pickFile(input)` |
| `recoverx:partitions:scan` | `devices.scanPartitions({deviceId})` |
| `recoverx:filesystems:detect` | `filesystems.detect(input)` |
| `recoverx:scan:start` | `scans.start(input)` |
| `recoverx:operations:cancel` | `scans.cancel(operationId)` |
| `recoverx:recovery:preview` | `recovery.preview(input)` |
| `recoverx:recovery:export` | `recovery.export(input)` |
| `recoverx:imaging:start` | `imaging.start(input)` |
| `recoverx:smart:query` | `smart.query({deviceId})` |
| `recoverx:dialog:directory` | `dialogs.pickDirectory(title?)` |
| `recoverx:dialog:saveFile` | `dialogs.saveFile({title?, defaultPath?})` |

Raw `ipcRenderer` is never exposed. Main-process per-method timeouts: partitions 30s, filesystems 20s, scan start 30s, cancel 10s, preview 60s, export start 30s, imaging start 30s, SMART 60s.

## CLI equivalents

The engine binary also supports direct CLI use:

```bash
recoverx-engine info
recoverx-engine devices
recoverx-engine serve
recoverx-engine --version
```
