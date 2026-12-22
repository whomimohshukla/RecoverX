# RecoverX

RecoverX is a desktop data-recovery application for **Windows 10/11 (x64)** and **Linux (x64)**. It pairs a hardened Electron + React desktop shell with a native Rust engine that discovers real storage devices and opens source media strictly read-only.

> **Project status: Feature-complete native implementation (Linux runtime verified).** Device discovery, read-only block access, MBR/GPT and filesystem detection, quick/deep/signature scans, real-byte preview, verified export, disk imaging with bad-block maps, and read-only SMART queries are implemented in the Rust engine and wired through validated Electron IPC to the desktop UI. Nothing is simulated: unavailable or unreadable data is reported honestly. **Windows code compiles for `x86_64-pc-windows-gnu` but has not yet been runtime-validated on real Windows hardware.** See [Implementation status](#implementation-status).

## Implementation status

| Area | Status | Details |
| --- | --- | --- |
| Desktop shell | ✅ Implemented | Electron main process with single-instance lock, controlled engine process lifecycle, context isolation, sandboxed preload, no Node integration, navigation/window-open blocking, strict CSP, permission denial. |
| Secure IPC | ✅ Implemented | Whitelisted channels only; Zod-validated requests and responses; structured errors preserved across IPC; sender frame/origin validation; native directory/save-file dialogs. |
| Native engine protocol | ✅ Implemented | Newline-delimited JSON over stdio with request ids, structured error codes, background operations, progress/terminal events and cancellation. |
| Device discovery — Linux | ✅ Implemented & tested | Reads `/sys/class/block`, `/proc/self/mountinfo`, `/run/udev/data` and `/dev/block/<major>:<minor>` (fallback `/dev/<name>`). Does not assume `/dev/sdX`; skips `loop`, `ram`, `zram`, `fd`. Detects system disk via mount parent chain and sysfs slaves. |
| Device discovery — Windows | ✅ Implemented (compile-checked) | SetupAPI `GUID_DEVINTERFACE_DISK` enumeration, `IOCTL_STORAGE_GET_DEVICE_NUMBER`, disk length/geometry, `STORAGE_DEVICE_DESCRIPTOR`, access-alignment descriptor, `FindFirstVolumeW` volume enumeration, volume extents, filesystem metadata, elevation check. Cross-compiled with `cargo check --target x86_64-pc-windows-gnu --all-targets`; runtime validation on Windows is still required. |
| Read-only block reader | ✅ Implemented | Linux `O_RDONLY` + positioned `pread`; Windows `CreateFileW` with `GENERIC_READ` only + `seek_read`. Maps disconnects and read errors to structured errors. No write path to sources exists. |
| Partition & filesystem detection | ✅ Implemented & tested | Reads MBR and GPT partition tables from raw media. On-disk detection for FAT12/16/32, exFAT, NTFS and ext2/3/4, independent of OS-reported metadata. |
| Quick scan | ✅ Implemented & tested | Walks FAT/exFAT/NTFS/ext2-4 metadata to enumerate live and deleted entries. NTFS reads MFT records, data runs, resident data, deleted flags and `$Bitmap`; ext2/3/4 reads the superblock, inodes, extents/indirect blocks and orphan deleted inodes. |
| Deep scan | ✅ Implemented & tested | Runs the filesystem metadata scan first, then validated signature carving across raw or damaged regions where metadata is missing. |
| Signature scan | ✅ Implemented & tested | Carves JPEG, PNG, GIF, PDF, ZIP, SQLite and MP4/MOV (QuickTime `qt  ` brand is saved as `.mov` with `video/quicktime`), validating box/file structure before reporting. `Conservative` and `Validated` modes; optional maximum carved file size (default 512 MiB). |
| Preview | ✅ Implemented & tested | `recovery.preview` re-opens the source read-only and returns real payload bytes as base64 (default 1 MiB, max 8 MiB). UI renders images and UTF-8 text inline plus a hex view for other types. |
| Verified export | ✅ Implemented & tested | Destination safety validation, per-file temp write, re-read and SHA-256 verification, per-file success/failure report, optional directory-structure preservation and overwrite control. |
| Disk imaging | ✅ Implemented & tested | Streams blocks read-only into a `.partial` image, zero-fills and records unreadable blocks in `.badblocks.txt`, optionally verifies the full SHA-256, renames on success, never overwrites an existing destination. |
| SMART monitoring | ✅ Implemented & tested (Linux) / compile-checked (Windows) | Linux parses `smartctl -j -a` read-only queries (ATA/NVMe attributes, health, temperature, power-on hours); missing tool, denied access or absent fields are reported as `unknown` with the real diagnostic note. Windows uses read-only `IOCTL_STORAGE_PREDICT_FAILURE` and `StorageDeviceTemperatureProperty` (compile-checked only). |
| Desktop UI | ✅ Implemented | Premium dark design system (Tailwind CSS v4, shadcn-style Radix components, Framer Motion, Zustand, TanStack Query): Overview dashboard, Drives browser with search/filter, device detail dialog, Recovery workflow (source selector plus **Open disk image** for `.img`/`.raw`/`.dd` files, probe, scan mode/options, live progress/cancel, filterable virtualized results, preview modal, export flow/report), Disk Imaging workflow, SMART Health page, Settings. Operation events are buffered by operation id in `src/stores/operation-store.ts`. |
| Packaging & CI | ✅ Linux packages verified locally | `electron-builder` config for Windows NSIS x64 and Linux AppImage/deb x64; native binary bundled as `extraResources`. Linux AppImage + deb x64 and unpacked package were built and the unpacked package was launched locally with live engine data. Windows NSIS config and workflow are ready but have not yet run on a Windows host. Installers are not published or signed. |
| Tests | ✅ Passing | Rust: 44 tests across core/platform/engine/recovery (Linux sysfs fixtures, protocol round-trip, safety validation, real ext4/NTFS/FAT images, synthetic exFAT, malformed image rejection, MP4/MOV carving, SMART parser fixtures, end-to-end disk-image open + scan/preview/export/imaging). Desktop: 31 Vitest tests (contracts, security, protocol integration, formatting, operation store, preview helpers, dashboard, recovery page incl. open-image flow, SMART page, preload channel sync). |

The engine reports all wired capabilities as `true` at startup:

```json
{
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
```

## Known limits and caveats

- **Windows runtime validation** — Windows code compiles for `x86_64-pc-windows-gnu`, but development and testing happened on Linux. Device enumeration, raw reads, path handling and the native SMART IOCTLs need validation on a real Windows host before claiming Windows runtime support.
- **SMART data availability** — Linux requires `smartmontools` (`smartctl`) installed and sufficient privilege to query the drive; otherwise the report is `unknown` with the actual error. USB bridges and virtual disks may not expose SMART data. On Windows only failure prediction and temperature are queried, so attributes/power-on hours are typically absent rather than fabricated.
- **Filesystem coverage** — FAT12/16/32, exFAT, NTFS and ext2/3/4 are supported. Other filesystems (APFS, XFS, Btrfs, ReFS, etc.) are not parsed; deep/signature scans can still carve supported file types from raw media.
- **Deleted-data realities** — SSD TRIM, encryption, overwritten blocks and damaged sectors can make data unrecoverable. RecoverX reports what the source actually contains rather than inventing entries.
- **Recovery sessions are in-memory** — Scan sessions live in the running engine process (max 8 concurrent sessions) and do not survive an engine restart. Re-run the scan after a restart.
- **Preview scope** — Previews return up to 8 MiB per request (UI requests 512 KiB). PDFs/ZIPs/SQLite are shown as a hex/byte preview rather than rendered, to keep the CSP strict.
- **Opened disk images** — `devices.openImage` / the **Open disk image** button accepts regular image files (`.img`, `.raw`, `.dd`, `.bin`), opens them read-only and exposes them as `image:disk:<hash>` devices for scanning, preview and export; partition-block devices are not required. MBR/GPT partitions inside an image are detected through `partitions.scan`.
- **Windows image / safe destination rules** — Destination validation rejects any path equal to or beneath a source mount point. On a system disk that hosts `/`, all local paths are rejected; write recovered output or images to another physical drive or removable media.
- **Signed installers / auto-update** — workflows build installers; code signing secrets are optional and not stored in the repository. No update server exists. `desktop/package.json` uses placeholder `homepage` (`https://recoverx.invalid`) and maintainer metadata that must be replaced before a public release.

## Safety guarantees

- Source devices are **always opened read-only**. Linux uses `O_RDONLY`; Windows requests `GENERIC_READ` only. No `GENERIC_WRITE`, no write ioctl, no mount, no lock, no repair/format command exists in the codebase.
- RecoverX never writes to a source drive and never recovers onto the source disk or its mount points (`validate_destination` in `recoverx-core`). Imaging destinations are additionally rejected if they are a source device path or already exist.
- Export writes each file to a temporary name, re-reads it, verifies SHA-256 and only then reports it as recovered. Imaging writes a `.partial` file, records unreadable blocks, verifies the hash when requested and renames only on success.
- SSD TRIM and overwrite warnings are shown in the UI. Deleted data on SSDs may be discarded by the drive firmware and cannot be recovered by any software.
- Device disconnects and read errors map to structured, recoverable errors; the engine process crash is surfaced and recoverable via restart. Long operations can be cancelled cooperatively.
- No secrets are hardcoded. No telemetry or network upload exists.

See [docs/SAFETY.md](docs/SAFETY.md) for the full policy and test guidance.

## Prerequisites

- **Node.js 22+** and npm
- **Rust stable** (installed via [rustup](https://rustup.rs)); make sure `cargo` is on `PATH` (`export PATH="$HOME/.cargo/bin:$PATH"`)
- **Linux:** Electron runtime libraries; for packaging AppImage/deb, `libarchive-tools`; optional `smartmontools` for SMART queries
- **Windows:** WebView/Electron runtime dependencies are bundled by the installer; Visual Studio Build Tools are required to compile the Rust engine (GitHub `windows-latest` runners include them)

## Quick start (development)

```bash
cd RecoverX
npm install
npm run native:build      # builds recoverx-engine --release and copies it to desktop/resources/bin
npm run dev               # compiles Electron TS, builds native engine, starts Vite + Electron
```

`npm run dev` picks a free loopback port dynamically (so another project already using `5173` does not block it), waits for Vite to respond before launching Electron, and supports passing Electron flags after `--`, for example `npm run dev --workspace @recoverx/desktop -- --remote-debugging-port=9229` from `desktop/`.

### Linux sandbox (`chrome-sandbox` / SUID helper)

On Ubuntu 24.04+ with AppArmor restricting unprivileged user namespaces, Electron/Chromium aborts with:

```text
The SUID sandbox helper binary was found, but is not configured correctly.
```

`npm run dev` and `npm run launch` detect this and automatically fall back to `--no-sandbox` with a warning so the app still opens (reduced Chromium process isolation; context isolation, sandboxed preload, no Node integration and IPC validation remain enabled). To restore the full Chromium sandbox, run once (and again after `npm install` or rebuilding packages):

```bash
# Run from the RecoverX project root
sudo chown root:root \
  node_modules/electron/dist/chrome-sandbox \
  desktop/release/linux-unpacked/chrome-sandbox
sudo chmod 4755 \
  node_modules/electron/dist/chrome-sandbox \
  desktop/release/linux-unpacked/chrome-sandbox
```

Or launch the packaged build through the wrapper, which applies the same automatic fallback:

```bash
npm run launch
# equivalent direct workaround:
desktop/release/linux-unpacked/recoverx --no-sandbox
```

To launch the already-built local packages on Linux:

```bash
# From a real desktop session (DISPLAY/WAYLAND_DISPLAY set)
desktop/release/linux-unpacked/recoverx
# or run the AppImage
./desktop/release/RecoverX-0.1.0-linux-x86_64.AppImage
# or install the .deb
sudo apt install ./desktop/release/RecoverX-0.1.0-linux-amd64.deb
```

### Try recovery safely with a disk image

No physical drive is needed: create a disposable ext4 image, add a file, delete it, then click **Open disk image** on the Recovery page and scan it (Quick scan).

```bash
mkdir -p /tmp/recoverx-demo/recovered
truncate -s 32M /tmp/recoverx-demo/disk.img
mkfs.ext4 -q -F -b 1024 /tmp/recoverx-demo/disk.img
printf 'RecoverX dummy deleted file payload\n' > /tmp/recoverx-demo/dummy.txt
debugfs -w -R "write /tmp/recoverx-demo/dummy.txt hello.txt" /tmp/recoverx-demo/disk.img
debugfs -w -R "rm hello.txt" /tmp/recoverx-demo/disk.img
```

The scan reports the deleted inode (`deleted_inode_<n>.bin`, marked deleted); preview returns its real bytes, and export writes a verified copy under the chosen destination (for example `/tmp/recoverx-demo/recovered`). Disk images are opened strictly read-only and are never mounted by RecoverX.

Other useful commands:

```bash
npm run typecheck         # renderer + Electron TypeScript checks
npm test                  # Vitest: contracts, security, protocol integration, UI, operation store, preload sync
npm run native:test       # cargo test --workspace (44 tests)
npm run native:check      # cargo check --workspace --all-targets
npm run build             # compile Electron main/preload + Vite renderer bundle
npm run launch            # launch the packaged linux-unpacked build with sandbox fallback detection
```

The engine protocol integration test (`desktop/tests/engine-protocol.test.ts`) spawns the built engine from `desktop/resources/bin`, so run `npm run native:build` before `npm test`.

### Running with raw device access

Device discovery works as a standard user, but opening raw disks read-only needs elevation:

- **Linux:** run with root privileges (for example `sudo npm run dev` in development) or install a udev rule granting your user read access to the relevant block devices. RecoverX never requests write access.
- **Windows:** right-click and **Run as administrator**, or launch from an elevated terminal.

The dashboard displays an explicit permission notice and per-device access state (`Readable`, `Elevated access`, `Unavailable`) instead of hiding permission failures.

## Packaging

```bash
npm run native:build
npm run package:win       # Windows NSIS x64 installer -> desktop/release/
npm run package:linux     # Linux AppImage + deb x64 -> desktop/release/
```

`electron-builder.yml` packages the following. Linux AppImage and deb outputs were built and verified locally (unpacked build launched and connected to the bundled engine); Windows NSIS is configured for the Windows workflow but has not been built on a Windows host yet.

Packages:

- `dist/` renderer bundle
- `dist-electron/` main + preload CommonJS bundles
- `resources/bin/recoverx-engine[.exe]` as an unpacked `extraResources` binary at `resources/bin/`

CI workflows:

- `.github/workflows/build-windows.yml` — typecheck, Rust tests, engine build, desktop tests, NSIS packaging, artifact upload. Optional signing secrets: `WIN_CSC_LINK`, `WIN_CSC_KEY_PASSWORD`.
- `.github/workflows/build-linux.yml` — typecheck, Rust tests, engine build, desktop tests, AppImage + deb packaging, artifact upload.

## Repository layout

```
RecoverX/
├── desktop/
│   ├── electron/
│   │   ├── main.ts              # app lifecycle, window, engine events
│   │   ├── preload.ts           # sandboxed, whitelisted contextBridge
│   │   ├── ipc.ts               # validated IPC handlers + dialogs
│   │   ├── security.ts          # CSP, navigation blocking, origin checks
│   │   └── engine/EngineClient.ts # child process + NDJSON protocol client
│   ├── shared/
│   │   ├── contracts.ts         # Zod schemas mirroring Rust serde types
│   │   └── ipc.ts               # channel whitelist + bridge types
│   ├── src/                     # React renderer, design system, pages, stores, queries
│   ├── tests/                   # Vitest test suites
│   ├── resources/               # icons + bundled engine binary (generated)
│   ├── electron-builder.yml
│   └── scripts/                 # dev.mjs, build-native.mjs
├── native/
│   ├── Cargo.toml               # Cargo workspace
│   └── crates/
│       ├── recoverx-core/       # domain types, protocol, errors, safety, module traits
│       ├── recoverx-platform/   # Linux sysfs/procfs/SMART + isolated Windows FFI
│       ├── recoverx-recovery/   # partition/filesystem scanners, carver, exporter, imager
│       └── recoverx-engine/     # NDJSON stdio server, sessions, operations, CLI
├── docs/
│   ├── ARCHITECTURE.md
│   ├── PROTOCOL.md
│   └── SAFETY.md
└── .github/workflows/
```

## Design references

The visual direction takes inspiration from leading recovery-tool marketing sites (including [CleverFiles / Disk Drill](https://www.cleverfiles.com/data-recovery-software.html)) while keeping RecoverX's own dark, precision-instrument identity. No third-party assets, copy or code were copied.

## Documentation

- [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md) — process model, crate boundaries, operation model, security model, data flow.
- [docs/PROTOCOL.md](docs/PROTOCOL.md) — NDJSON engine protocol, requests, responses, events, error codes.
- [docs/SAFETY.md](docs/SAFETY.md) — read-only enforcement, destination validation, export/imaging verification, disposable-image testing approach.

## Next steps

1. Runtime validation on real Windows hardware (device discovery, raw reads, volume handling, SMART IOCTLs) and completing the Windows NSIS build on a Windows host.
2. Broader filesystem coverage (XFS, Btrfs, APFS/ReFS) and additional carved formats.
3. Signed installers, release publishing, and optional update channel.
